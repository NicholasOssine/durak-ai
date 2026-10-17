use crate::cards::{DECK_SIZE, suit};
use crate::endgame;
use crate::engine::{Action, Durak, MAX_TALON, Phase};
use crate::hand::Hand;
use crate::rollout::softmax_action;
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::SmallRng;
use rand::seq::SliceRandom;
use std::sync::Mutex;
use std::thread;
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

fn determinize(game: &Durak, player: usize, rng: &mut SmallRng) -> Durak {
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
    unknown[..count].shuffle(rng);

    let opponent_size = game.hands[opponent].len();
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
    children: Vec<(Action, usize)>,
    player: Option<usize>,
    visits: u32,
    wins: f64,
    available: u32,
}

impl Node {
    fn new(parent: Option<usize>, player: Option<usize>) -> Node {
        Node {
            parent,
            children: Vec::new(),
            player,
            visits: 0,
            wins: 0.0,
            available: 0,
        }
    }
}

fn is_untried(node: &Node, action: Action) -> bool {
    !node
        .children
        .iter()
        .any(|(child_action, _)| *child_action == action)
}

fn untried_count(node: &Node, actions: &[Action]) -> usize {
    actions
        .iter()
        .filter(|action| is_untried(node, **action))
        .count()
}

fn nth_untried(node: &Node, actions: &[Action], n: usize) -> Action {
    actions
        .iter()
        .copied()
        .filter(|action| is_untried(node, *action))
        .nth(n)
        .unwrap()
}

fn add_child(tree: &mut Vec<Node>, parent: usize, action: Action, player: usize) -> usize {
    let child = tree.len();
    tree.push(Node::new(Some(parent), Some(player)));
    tree[parent].children.push((action, child));
    child
}

fn uct_score(node: &Node) -> f64 {
    let exploitation = node.wins / node.visits as f64;
    let exploration = EXPLORATION * ((node.available as f64).ln() / node.visits as f64).sqrt();
    exploitation + exploration
}

fn uct_select(tree: &mut [Node], node: usize, actions: &[Action]) -> (Action, usize) {
    let mut legal = Vec::new();

    for &action in actions {
        for &(child_action, child) in &tree[node].children {
            if child_action == action {
                legal.push((action, child));
                break;
            }
        }
    }

    for &(_, child) in &legal {
        tree[child].available += 1;
    }

    let mut best = legal[0];
    let mut best_score = f64::NEG_INFINITY;
    for &(action, child) in &legal {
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
                node.wins += player_0_value;
            } else {
                node.wins += 1.0 - player_0_value;
            }
        }
        current = node.parent;
    }
}

fn select(tree: &mut [Node], state: &mut Durak) -> (usize, crate::engine::ActionList) {
    let mut node = 0;
    let mut actions = state.get_actions();
    tree[node].visits += 1;

    while state.phase != Phase::Over && untried_count(&tree[node], actions.as_slice()) == 0 {
        let (action, child) = uct_select(tree, node, actions.as_slice());
        state.apply(action);
        node = child;
        tree[node].visits += 1;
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
    let count = untried_count(&tree[node], actions);
    let action = nth_untried(&tree[node], actions, rng.random_range(0..count));
    let player = state.current_player();

    state.apply(action);
    let child = add_child(tree, node, action, player);
    tree[child].visits += 1;
    child
}

fn iterate(tree: &Mutex<Vec<Node>>, game: &Durak, player: usize, rng: &mut SmallRng) {
    let mut state = determinize(game, player, rng);
    let node = {
        let mut tree = tree.lock().unwrap();
        let (node, actions) = select(&mut tree, &mut state);

        if state.phase == Phase::Over {
            node
        } else {
            expand(&mut tree, node, &mut state, actions.as_slice(), rng)
        }
    };

    let result = simulate(&mut state, rng);
    backpropagate(&mut tree.lock().unwrap(), node, result);
}

fn deduced(game: &Durak, player: usize) -> Durak {
    let mut state = *game;
    state.hands[1 - player] = game.hidden_from(player);
    state
}

fn search_tree(game: &Durak, player: usize, budget: Duration, rng: &mut SmallRng) -> Vec<Node> {
    let tree = Mutex::new(vec![Node::new(None, None)]);
    let start = Instant::now();

    loop {
        iterate(&tree, game, player, rng);
        if start.elapsed() >= budget {
            break;
        }
    }
    tree.into_inner().unwrap()
}

fn root_visits(
    game: &Durak,
    player: usize,
    budget: Duration,
    rng: &mut SmallRng,
) -> Vec<(Action, u32)> {
    let tree = search_tree(game, player, budget, rng);
    let mut visits = Vec::new();

    for &(action, child) in &tree[0].children {
        visits.push((action, tree[child].visits));
    }
    visits
}

fn add_visits(totals: &mut Vec<(Action, u32)>, visits: &[(Action, u32)]) {
    for &(action, count) in visits {
        if let Some(total) = totals
            .iter_mut()
            .find(|(other_action, _)| *other_action == action)
        {
            total.1 += count;
        } else {
            totals.push((action, count));
        }
    }
}

pub fn ismcts_action(game: &Durak, budget: Duration, rng: &mut SmallRng) -> Action {
    let player = game.current_player();

    if game.talon_len == 0 {
        if let Some(action) = endgame::best_action(&deduced(game, player), endgame::NODES) {
            return action;
        }
    }
    let seeds: [u64; THREADS] = std::array::from_fn(|_| rng.random());
    let trees = thread::scope(|scope| {
        let mut searches = Vec::new();

        for seed in seeds {
            searches.push(scope.spawn(move || {
                let mut tree_rng = SmallRng::seed_from_u64(seed);
                root_visits(game, player, budget, &mut tree_rng)
            }));
        }

        let mut trees = Vec::new();
        for search in searches {
            trees.push(search.join().unwrap());
        }
        trees
    });

    let mut totals = Vec::new();
    for visits in &trees {
        add_visits(&mut totals, visits);
    }

    let mut best = totals[0];
    for &(action, count) in &totals {
        if count > best.1 {
            best = (action, count);
        }
    }
    best.0
}
