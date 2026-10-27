use crate::cards::{DECK_SIZE, suit};
use crate::endgame;
use crate::engine::{Action, Durak, MAX_ACTIONS, MAX_TALON, Phase};
use crate::hand::Hand;
use crate::pool::{Task, ThreadPool};
use crate::rollout::softmax_action;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;
use rand::seq::SliceRandom;
use std::sync::mpsc::channel;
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

fn determinize(game: &Durak, player: usize, known_cards: Hand, rng: &mut SmallRng) -> Durak {
    let mut state = *game;
    let opponent = 1 - player;
    let mut unknown = [0; DECK_SIZE];
    let mut count = 0;

    for card in game.hidden_from(player).cards() {
        if game.talon_len > 0 && card == game.trump_card {
            continue;
        }
        unknown[count] = card;
        count += 1;
    }
    let mut known_count = 0;
    for index in 0..count {
        if known_cards.contains(unknown[index]) {
            unknown.swap(known_count, index);
            known_count += 1;
        }
    }

    let opponent_size = game.hands[opponent].len();
    if known_count > opponent_size {
        known_count = 0;
    }
    unknown[known_count..count].shuffle(rng);
    let mut opponent_hand = Hand::new();
    for &card in &unknown[..opponent_size] {
        opponent_hand.add(card);
    }
    state.hands[opponent] = opponent_hand;

    let rest = &unknown[opponent_size..count];
    state.talon = [0; MAX_TALON];
    if game.talon_len > 0 {
        state.talon[0] = game.trump_card;
        state.talon[1..=rest.len()].copy_from_slice(rest);
        state.talon_len = rest.len() + 1;
    } else {
        state.talon[..rest.len()].copy_from_slice(rest);
        state.talon_len = rest.len();
    }
    state
}

struct Node {
    parent: Option<usize>,
    action: Option<Action>,
    first_child: Option<usize>,
    next_sibling: Option<usize>,
    children: Vec<(Action, usize)>,
    player: Option<usize>,
    visits: u32,
    wins: f64,
    available: u32,
}

impl Node {
    fn new(parent: Option<usize>, action: Option<Action>, player: Option<usize>) -> Node {
        Node {
            parent,
            action,
            first_child: None,
            next_sibling: None,
            children: Vec::new(),
            player,
            visits: 0,
            wins: 0.0,
            available: 0,
        }
    }

    fn visit(&mut self) {
        self.visits += 1;
    }

    fn add_win(&mut self, value: f64) {
        self.wins += value;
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
    !tree[node]
        .children
        .iter()
        .any(|(taken, _)| *taken == action)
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
    tree[parent].children.push((action, child));
    child
}

fn uct_score(node: &Node) -> f64 {
    let visits = node.visits as f64;
    let available = node.available as f64;
    let exploitation = node.wins / visits;
    let exploration = EXPLORATION * (available.ln() / visits).sqrt();
    exploitation + exploration
}

fn child_of(tree: &[Node], node: usize, action: Action) -> usize {
    tree[node]
        .children
        .iter()
        .find(|(taken, _)| *taken == action)
        .unwrap()
        .1
}

fn uct_select(tree: &mut [Node], node: usize, actions: &[Action]) -> (Action, usize) {
    let mut legal = [0; MAX_ACTIONS];

    for (index, &action) in actions.iter().enumerate() {
        legal[index] = child_of(tree, node, action);
        tree[legal[index]].available += 1;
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

fn backpropagate(tree: &mut [Node], start: usize, player_0_value: f64) {
    let mut current = Some(start);

    while let Some(index) = current {
        let node = &mut tree[index];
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

fn select(tree: &mut [Node], state: &mut Durak) -> (usize, crate::engine::ActionList) {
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
    tree: &mut Vec<Node>,
    game: &Durak,
    player: usize,
    known_cards: Hand,
    rng: &mut SmallRng,
) {
    let mut state = determinize(game, player, known_cards, rng);
    let (node, actions) = select(tree, &mut state);

    let node = if state.phase == Phase::Over {
        node
    } else {
        expand(tree, node, &mut state, actions.as_slice(), rng)
    };

    let result = simulate(&mut state, rng);
    backpropagate(tree, node, result);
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
) -> Vec<(Action, u32)> {
    let mut tree = vec![Node::new(None, None, None)];
    let start = Instant::now();

    loop {
        iterate(&mut tree, game, player, known_cards, rng);
        if start.elapsed() >= budget {
            break;
        }
    }

    let mut visits = Vec::new();
    for &(action, child) in &tree[0].children {
        visits.push((action, tree[child].visits));
    }
    visits
}

fn add_visits(totals: &mut Vec<(Action, u32)>, visits: &[(Action, u32)]) {
    for &(action, count) in visits {
        match totals.iter_mut().find(|(taken, _)| *taken == action) {
            Some(total) => total.1 += count,
            None => totals.push((action, count)),
        }
    }
}

fn root_visits(
    game: &Durak,
    player: usize,
    budget: Duration,
    known_cards: Hand,
    rng: &mut SmallRng,
    pool: &ThreadPool,
) -> Vec<(Action, u32)> {
    let game = *game;
    let (send, receive) = channel();
    let mut tasks = Vec::new();

    for _ in 0..THREADS {
        let seed = rng.random();
        let send = send.clone();

        tasks.push(Box::new(move || {
            let mut thread_rng = SmallRng::seed_from_u64(seed);
            let visits = search_tree(&game, player, budget, known_cards, &mut thread_rng);
            send.send(visits).unwrap();
        }) as Task);
    }

    pool.run(tasks);

    let mut totals = Vec::new();
    for _ in 0..THREADS {
        add_visits(&mut totals, &receive.recv().unwrap());
    }
    totals
}

pub fn ismcts_action(
    game: &Durak,
    budget: Duration,
    known_cards: Hand,
    rng: &mut SmallRng,
    pool: &ThreadPool,
) -> Action {
    let actions = game.get_actions();
    if actions.len() == 1 || budget.is_zero() {
        return actions[0];
    }

    let player = game.current_player();
    let started = Instant::now();

    if game.talon_len == 0 {
        if let Some(action) = endgame::best_action(&deduced(game, player), endgame::NODES, budget) {
            return action;
        }
    }

    let budget = budget.saturating_sub(started.elapsed());
    if budget.is_zero() {
        return actions[0];
    }

    let visits = root_visits(game, player, budget, known_cards, rng, pool);
    let mut best = (actions[0], 0);
    for &(action, count) in &visits {
        if count > best.1 {
            best = (action, count);
        }
    }
    best.0
}
