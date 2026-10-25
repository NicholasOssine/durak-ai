use crate::cards::{Card, DECK_SIZE, suit};
use crate::endgame;
use crate::engine::{Action, Durak, MAX_ACTIONS, MAX_TALON, Phase};
use crate::hand::Hand;
use crate::pool::{Task, ThreadPool};
use crate::rollout::softmax_action;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;
use rand::seq::SliceRandom;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

const ROLLOUT_DEPTH: usize = 24;
const HAND_WEIGHT: f64 = 1.0;
const TRUMP_WEIGHT: f64 = 0.9;
const VALUE_SCALE: f64 = 1.0;
const EXPLORATION: f64 = 0.7;
pub const THREADS: usize = 4;

fn trumps(game: &Durak, player: usize) -> usize {
    game.hands[player]
        .cards()
        .filter(|card| suit(*card) == game.trump)
        .count()
}

fn positional_value(game: &Durak) -> f64 {
    let hand_difference = game.hands[0].len() as f64 - game.hands[1].len() as f64;
    let trump_difference = trumps(game, 0) as f64 - trumps(game, 1) as f64;
    let advantage = -HAND_WEIGHT * hand_difference + TRUMP_WEIGHT * trump_difference;

    1.0 / (1.0 + (-advantage / VALUE_SCALE).exp())
}

fn value(game: &Durak) -> f64 {
    if game.phase != Phase::Over {
        return positional_value(game);
    }

    match game.durak {
        None => 0.5,
        Some(1) => 1.0,
        Some(_) => 0.0,
    }
}

fn simulate(game: &mut Durak, rng: &mut SmallRng) -> f64 {
    for _ in 0..ROLLOUT_DEPTH {
        if game.phase == Phase::Over {
            break;
        }
        let action = softmax_action(game, rng);
        game.apply(action);
    }
    value(game)
}

struct Deal {
    cards: [Card; DECK_SIZE],
    len: usize,
    known_count: usize,
    opponent_size: usize,
    next: usize,
}

impl Deal {
    fn new(game: &Durak, player: usize, known_cards: Hand) -> Deal {
        let opponent = 1 - player;
        let mut cards = [0; DECK_SIZE];
        let mut len = 0;

        for card in game.hidden_from(player).cards() {
            if game.talon_len > 0 && card == game.trump_card {
                continue;
            }
            cards[len] = card;
            len += 1;
        }

        let mut known_count = 0;
        for index in 0..len {
            if known_cards.contains(cards[index]) {
                cards.swap(known_count, index);
                known_count += 1;
            }
        }

        let opponent_size = game.hands[opponent].len();
        if known_count > opponent_size {
            known_count = 0;
        }

        Deal {
            cards,
            len,
            known_count,
            opponent_size,
            next: len,
        }
    }

    fn sample(&mut self, game: &Durak, player: usize, rng: &mut SmallRng) -> Durak {
        let needed = self.opponent_size - self.known_count;
        if needed == 0 {
            self.cards[self.known_count..self.len].shuffle(rng);
        } else if self.next + needed > self.len {
            self.cards[self.known_count..self.len].shuffle(rng);
            self.next = self.known_count;
        }
        let start = self.next;
        self.next += needed;

        let mut state = *game;
        let opponent = 1 - player;
        let mut opponent_hand = Hand::new();
        for &card in &self.cards[..self.known_count] {
            opponent_hand.add(card);
        }
        for &card in &self.cards[start..start + needed] {
            opponent_hand.add(card);
        }
        state.hands[opponent] = opponent_hand;

        state.talon = [0; MAX_TALON];
        let mut talon_len = 0;
        if game.talon_len > 0 {
            state.talon[0] = game.trump_card;
            talon_len = 1;
        }
        for index in self.known_count..self.len {
            if index < start || index >= start + needed {
                state.talon[talon_len] = self.cards[index];
                talon_len += 1;
            }
        }
        state.talon_len = talon_len;
        state
    }
}

struct Node {
    parent: Option<usize>,
    action: Option<Action>,
    first_child: Option<usize>,
    next_sibling: Option<usize>,
    player: Option<usize>,
    visits: AtomicU32,
    wins: AtomicU64,
    available: AtomicU32,
}

impl Node {
    fn new(parent: Option<usize>, action: Option<Action>, player: Option<usize>) -> Node {
        Node {
            parent,
            action,
            first_child: None,
            next_sibling: None,
            player,
            visits: AtomicU32::new(0),
            wins: AtomicU64::new(0.0f64.to_bits()),
            available: AtomicU32::new(0),
        }
    }

    fn visit(&self) {
        self.visits.fetch_add(1, Ordering::Relaxed);
    }

    fn add_win(&self, value: f64) {
        let mut old = self.wins.load(Ordering::Relaxed);

        loop {
            let new = (f64::from_bits(old) + value).to_bits();
            match self
                .wins
                .compare_exchange_weak(old, new, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(value) => old = value,
            }
        }
    }
}

fn children(tree: &[Node], node: usize) -> impl Iterator<Item = usize> + '_ {
    let mut next = tree[node].first_child;

    std::iter::from_fn(move || {
        let child = next?;
        next = tree[child].next_sibling;
        Some(child)
    })
}

fn is_untried(tree: &[Node], node: usize, action: Action) -> bool {
    !children(tree, node).any(|child| tree[child].action == Some(action))
}

fn untried_count(tree: &[Node], node: usize, actions: &[Action]) -> usize {
    actions
        .iter()
        .filter(|action| is_untried(tree, node, **action))
        .count()
}

fn nth_untried(tree: &[Node], node: usize, actions: &[Action], n: usize) -> Action {
    actions
        .iter()
        .copied()
        .filter(|action| is_untried(tree, node, *action))
        .nth(n)
        .unwrap()
}

fn add_child(tree: &mut Vec<Node>, parent: usize, action: Action, player: usize) -> usize {
    let child = tree.len();
    tree.push(Node::new(Some(parent), Some(action), Some(player)));
    tree[child].next_sibling = tree[parent].first_child;
    tree[parent].first_child = Some(child);
    child
}

fn uct_score(node: &Node) -> f64 {
    let visits = node.visits.load(Ordering::Relaxed) as f64;
    let wins = f64::from_bits(node.wins.load(Ordering::Relaxed));
    let available = node.available.load(Ordering::Relaxed) as f64;
    let exploitation = wins / visits;
    let exploration = EXPLORATION * (available.ln() / visits).sqrt();
    exploitation + exploration
}

fn child_of(tree: &[Node], node: usize, action: Action) -> usize {
    children(tree, node)
        .find(|child| tree[*child].action == Some(action))
        .unwrap()
}

fn uct_select(tree: &[Node], node: usize, actions: &[Action]) -> (Action, usize) {
    let mut legal = [0; MAX_ACTIONS];

    for (index, &action) in actions.iter().enumerate() {
        legal[index] = child_of(tree, node, action);
        tree[legal[index]].available.fetch_add(1, Ordering::Relaxed);
    }

    let mut best = (actions[0], legal[0]);
    let mut best_score = f64::NEG_INFINITY;
    for (index, &action) in actions.iter().enumerate() {
        let child = legal[index];
        let score = uct_score(&tree[child]);
        if score > best_score {
            best = (action, child);
            best_score = score;
        }
    }
    best
}

fn backpropagate(tree: &[Node], start: usize, player_0_value: f64) {
    let mut current = Some(start);

    while let Some(index) = current {
        let node = &tree[index];
        if let Some(player) = node.player {
            if player == 0 {
                node.add_win(player_0_value);
            } else {
                node.add_win(1.0 - player_0_value);
            }
        }
        current = node.parent;
    }
}

fn select(tree: &[Node], state: &mut Durak) -> (usize, crate::engine::ActionList) {
    let mut node = 0;
    let mut actions = state.get_actions();
    tree[node].visit();

    while state.phase != Phase::Over && untried_count(tree, node, actions.as_slice()) == 0 {
        let (action, child) = uct_select(tree, node, actions.as_slice());
        state.apply(action);
        node = child;
        tree[node].visit();
        actions = state.get_actions();
    }

    (node, actions)
}

fn expand(
    tree: &mut Vec<Node>,
    node: usize,
    state: &mut Durak,
    actions: &[Action],
    rng: &mut SmallRng,
) -> usize {
    let count = untried_count(tree, node, actions);
    if count == 0 {
        return node;
    }

    let action = nth_untried(tree, node, actions, rng.random_range(0..count));
    let player = state.current_player();

    state.apply(action);
    let child = add_child(tree, node, action, player);
    tree[child].visit();
    child
}

fn iterate(
    tree: &RwLock<Vec<Node>>,
    deal: &mut Deal,
    game: &Durak,
    player: usize,
    rng: &mut SmallRng,
) {
    let mut state = deal.sample(game, player, rng);
    let (node, actions) = {
        let tree = tree.read().unwrap();
        select(&tree, &mut state)
    };

    let node = if state.phase == Phase::Over {
        node
    } else {
        let mut tree = tree.write().unwrap();
        expand(&mut tree, node, &mut state, actions.as_slice(), rng)
    };

    let result = simulate(&mut state, rng);
    backpropagate(&tree.read().unwrap(), node, result);
}

fn deduced(game: &Durak, player: usize) -> Durak {
    let mut state = *game;
    state.hands[1 - player] = game.hidden_from(player);
    state
}

fn search_tree(
    game: &Durak,
    player: usize,
    budget: Duration,
    known_cards: Hand,
    rng: &mut SmallRng,
    pool: &ThreadPool,
) -> Arc<RwLock<Vec<Node>>> {
    let tree = Arc::new(RwLock::new(vec![Node::new(None, None, None)]));
    let game = *game;
    let mut tasks = Vec::new();

    for _ in 0..THREADS {
        let seed = rng.random();
        let tree = Arc::clone(&tree);

        tasks.push(Box::new(move || {
            let mut thread_rng = SmallRng::seed_from_u64(seed);
            let mut deal = Deal::new(&game, player, known_cards);
            let start = Instant::now();

            loop {
                iterate(&tree, &mut deal, &game, player, &mut thread_rng);
                if start.elapsed() >= budget {
                    break;
                }
            }
        }) as Task);
    }

    pool.run(tasks);
    tree
}

fn root_visits(
    game: &Durak,
    player: usize,
    budget: Duration,
    known_cards: Hand,
    rng: &mut SmallRng,
    pool: &ThreadPool,
) -> Vec<(Action, u32)> {
    let tree = search_tree(game, player, budget, known_cards, rng, pool);
    let tree = tree.read().unwrap();
    let mut visits = Vec::new();

    for child in children(&tree, 0) {
        visits.push((
            tree[child].action.unwrap(),
            tree[child].visits.load(Ordering::Relaxed),
        ));
    }
    visits
}

pub fn ismcts_action(
    game: &Durak,
    budget: Duration,
    known_cards: Hand,
    rng: &mut SmallRng,
    pool: &ThreadPool,
) -> Action {
    let player = game.current_player();

    if game.talon_len == 0 {
        if let Some(action) = endgame::best_action(&deduced(game, player), endgame::NODES) {
            return action;
        }
    }
    let visits = root_visits(game, player, budget, known_cards, rng, pool);
    let mut best = visits[0];
    for &(action, count) in &visits {
        if count > best.1 {
            best = (action, count);
        }
    }
    best.0
}
