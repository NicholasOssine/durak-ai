use crate::cards::{Card, rank, suit};
use crate::engine::{Action, Durak, MAX_ACTIONS};
use rand::RngExt;
use rand::rngs::SmallRng;
use std::sync::LazyLock;

const TEMPERATURE: f64 = 2.0;
const MAX_COST: usize = 17;
const TAKE_COST: usize = 99;

static CARD_WEIGHTS: LazyLock<[f64; MAX_COST + 1]> =
    LazyLock::new(|| std::array::from_fn(|cost| (-(cost as f64) / TEMPERATURE).exp()));
static TAKE_WEIGHT: LazyLock<f64> = LazyLock::new(|| (-(TAKE_COST as f64) / TEMPERATURE).exp());

fn cost(card: Card, trump: u8) -> u8 {
    rank(card) + if suit(card) == trump { 9 } else { 0 }
}

fn action_weight(action: Action, trump: u8) -> f64 {
    match action {
        Action::Attack(card) | Action::Defend(card) => CARD_WEIGHTS[cost(card, trump) as usize],
        Action::Take | Action::End => *TAKE_WEIGHT,
    }
}

pub fn softmax_action(game: &Durak, rng: &mut SmallRng) -> Action {
    let actions = game.get_actions();
    if actions.len() == 1 {
        return actions[0];
    }

    let mut weights = [0.0; MAX_ACTIONS];
    let mut total = 0.0;
    for (index, action) in actions.iter().enumerate() {
        weights[index] = action_weight(action, game.trump);
        total += weights[index];
    }
    let target = rng.random::<f64>() * total;
    let mut running = 0.0;

    for index in 0..actions.len() {
        running += weights[index];
        if running >= target {
            return actions[index];
        }
    }

    actions[actions.len() - 1]
}
