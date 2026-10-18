use crate::hand::Hand;

pub struct Beliefs {
    pub known_cards: Hand,
}

impl Default for Beliefs {
    fn default() -> Beliefs {
        Beliefs {
            known_cards: Hand::new(),
        }
    }
}
