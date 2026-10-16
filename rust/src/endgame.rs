use crate::engine::{Action, Durak, MAX_TABLE, Phase, Table};
use crate::hand::Hand;
use std::collections::HashMap;

pub const NODES: u32 = 120_000;

#[derive(Clone, Copy)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

fn utility(game: &Durak) -> i8 {
    match game.durak {
        None => 0,
        Some(1) => 1,
        Some(_) => -1,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct StateKey {
    hands: [Hand; 2],
    table: Table,
    table_len: usize,
    trump: u8,
    attacker: usize,
    phase: Phase,
    max_attacks: usize,
}

impl StateKey {
    fn new(game: &Durak) -> StateKey {
        let mut table = [(0, None); MAX_TABLE];
        table[..game.table_len].copy_from_slice(&game.table[..game.table_len]);

        StateKey {
            hands: game.hands,
            table,
            table_len: game.table_len,
            trump: game.trump,
            attacker: game.attacker,
            phase: game.phase,
            max_attacks: game.max_attacks,
        }
    }
}

struct Solver {
    nodes_left: u32,
    seen: HashMap<StateKey, (i8, Bound)>,
}

impl Solver {
    fn minimax(&mut self, game: &Durak, mut alpha: i8, mut beta: i8) -> Option<i8> {
        if self.nodes_left == 0 {
            return None;
        }
        self.nodes_left -= 1;

        if game.phase == Phase::Over {
            return Some(utility(game));
        }

        let original_alpha = alpha;
        let original_beta = beta;
        let key = StateKey::new(game);
        if let Some(&(value, bound)) = self.seen.get(&key) {
            match bound {
                Bound::Exact => return Some(value),
                Bound::Lower if value >= beta => return Some(value),
                Bound::Upper if value <= alpha => return Some(value),
                Bound::Lower => alpha = alpha.max(value),
                Bound::Upper => beta = beta.min(value),
            }
        }

        let value = if game.current_player() == 0 {
            let mut value = i8::MIN;
            for action in game.get_actions().iter() {
                let mut child = *game;
                child.apply(action);
                value = value.max(self.minimax(&child, alpha, beta)?);
                alpha = alpha.max(value);
                if value >= beta {
                    break;
                }
            }
            value
        } else {
            let mut value = i8::MAX;
            for action in game.get_actions().iter() {
                let mut child = *game;
                child.apply(action);
                value = value.min(self.minimax(&child, alpha, beta)?);
                beta = beta.min(value);
                if value <= alpha {
                    break;
                }
            }
            value
        };

        let bound = if value <= original_alpha {
            Bound::Upper
        } else if value >= original_beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        self.seen.insert(key, (value, bound));
        Some(value)
    }
}

pub fn best_action(game: &Durak, nodes: u32) -> Option<Action> {
    let mut solver = Solver {
        nodes_left: nodes,
        seen: HashMap::new(),
    };
    let mut chosen_action = None;

    if game.current_player() == 0 {
        let mut chosen_value = i8::MIN;
        for action in game.get_actions().iter() {
            let mut child = *game;
            child.apply(action);
            let value = solver.minimax(&child, chosen_value, i8::MAX)?;
            if value > chosen_value {
                chosen_action = Some(action);
                chosen_value = value;
            }
        }
    } else {
        let mut chosen_value = i8::MAX;
        for action in game.get_actions().iter() {
            let mut child = *game;
            child.apply(action);
            let value = solver.minimax(&child, i8::MIN, chosen_value)?;
            if value < chosen_value {
                chosen_action = Some(action);
                chosen_value = value;
            }
        }
    }

    chosen_action
}
