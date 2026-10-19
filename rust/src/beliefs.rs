use crate::engine::{Action, Durak, MAX_TALON, Phase};
use crate::hand::Hand;

pub struct Beliefs {
    pub known_cards: Hand,
}

impl Beliefs {
    pub fn update(&mut self, game: &Durak, player: usize) {
        if game.talon_len == MAX_TALON {
            self.known_cards = Hand::new();
        }

        let hidden_cards = game.hidden_from(player);
        let mut known_cards = Hand::new();

        for card in self.known_cards.cards() {
            if hidden_cards.contains(card) {
                known_cards.add(card);
            }
        }
        self.known_cards = known_cards;
    }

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
