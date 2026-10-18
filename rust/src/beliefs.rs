use crate::engine::{Action, Durak, Phase};
use crate::hand::Hand;

pub struct Beliefs {
    pub known_cards: Hand,
}

impl Beliefs {
    pub fn record_take(&mut self, game: &Durak, action: Action) {
        if action != Action::End || game.phase != Phase::Taking {
            return;
        }

        for &(attack, defence) in &game.table[..game.table_len] {
            self.known_cards.add(attack);
            if let Some(card) = defence {
                self.known_cards.add(card);
            }
        }
    }
}

impl Default for Beliefs {
    fn default() -> Beliefs {
        Beliefs {
            known_cards: Hand::new(),
        }
    }
}
