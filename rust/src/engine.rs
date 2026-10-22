use crate::cards::{Card, DECK_SIZE, beats, rank};
use crate::hand::Hand;

pub const HAND_SIZE: usize = 6;
pub const MAX_TALON: usize = 24;
pub const MAX_TABLE: usize = 6;
pub type Table = [(Card, Option<Card>); MAX_TABLE];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Attack(Card),
    Defend(Card),
    Take,
    End,
}

pub const MAX_ACTIONS: usize = DECK_SIZE + 1;

#[derive(Clone, Copy)]
pub struct ActionList {
    items: [Action; MAX_ACTIONS],
    len: usize,
}

impl ActionList {
    fn new() -> ActionList {
        ActionList {
            items: [Action::Take; MAX_ACTIONS],
            len: 0,
        }
    }

    fn push(&mut self, action: Action) {
        self.items[self.len] = action;
        self.len += 1;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_slice(&self) -> &[Action] {
        &self.items[..self.len]
    }

    pub fn iter(&self) -> impl Iterator<Item = Action> + '_ {
        self.as_slice().iter().copied()
    }
}

impl std::ops::Index<usize> for ActionList {
    type Output = Action;

    fn index(&self, index: usize) -> &Action {
        &self.items[index]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Phase {
    Attack,
    Defend,
    Taking,
    Over,
}

#[derive(Clone, Copy)]
pub struct Durak {
    pub hands: [Hand; 2],
    pub talon: [Card; MAX_TALON],
    pub talon_len: usize,
    pub trump_card: Card,
    pub trump: u8,
    pub attacker: usize,
    pub table: Table,
    pub table_len: usize,
    pub discard: Hand,
    pub phase: Phase,
    pub max_attacks: usize,
    pub durak: Option<usize>,
}

impl Durak {
    pub fn get_actions(&self) -> ActionList {
        let mut actions = ActionList::new();
        if self.phase == Phase::Over {
            return actions;
        }

        if self.phase == Phase::Defend {
            let defender = 1 - self.attacker;
            let attack_card = self.table[self.table_len - 1].0;
            for card in self.hands[defender].cards() {
                if beats(attack_card, card, self.trump) {
                    actions.push(Action::Defend(card));
                }
            }
            actions.push(Action::Take);
            return actions;
        }

        if self.phase == Phase::Attack && self.table_len == 0 {
            for card in self.hands[self.attacker].cards() {
                actions.push(Action::Attack(card));
            }
            return actions;
        }

        if self.table_len < self.max_attacks {
            let mut table_ranks = [false; 9];
            for &(attack, defence) in &self.table[..self.table_len] {
                table_ranks[rank(attack) as usize] = true;
                if let Some(card) = defence {
                    table_ranks[rank(card) as usize] = true;
                }
            }

            for card in self.hands[self.attacker].cards() {
                if table_ranks[rank(card) as usize] {
                    actions.push(Action::Attack(card));
                }
            }
        }

        actions.push(Action::End);
        actions
    }

    pub fn current_player(&self) -> usize {
        if self.phase == Phase::Defend {
            1 - self.attacker
        } else {
            self.attacker
        }
    }

    pub fn hidden_from(&self, player: usize) -> Hand {
        let mut seen = self.hands[player];

        for card in self.discard.cards() {
            seen.add(card);
        }
        for &(attack, defence) in &self.table[..self.table_len] {
            seen.add(attack);
            if let Some(card) = defence {
                seen.add(card);
            }
        }

        let mut hidden = Hand::new();
        for card in 0..DECK_SIZE as Card {
            if !seen.contains(card) {
                hidden.add(card);
            }
        }
        hidden
    }

    fn draw(&mut self, player: usize) {
        while self.hands[player].len() < HAND_SIZE && self.talon_len > 0 {
            self.talon_len -= 1;
            self.hands[player].add(self.talon[self.talon_len]);
        }
    }

    fn end_bout(&mut self) {
        let defender = 1 - self.attacker;
        let mut played = Hand::new();

        for &(attack, defence) in &self.table[..self.table_len] {
            played.add(attack);
            if let Some(card) = defence {
                played.add(card);
            }
        }

        if self.phase == Phase::Taking {
            for card in played.cards() {
                self.hands[defender].add(card);
            }
        } else {
            for card in played.cards() {
                self.discard.add(card);
            }
        }

        self.table_len = 0;
        self.draw(self.attacker);
        self.draw(defender);

        if self.talon_len == 0
            && (self.hands[self.attacker].is_empty() || self.hands[defender].is_empty())
        {
            self.phase = Phase::Over;
            if self.hands[self.attacker].is_empty() && self.hands[defender].is_empty() {
                self.durak = None;
            } else if self.hands[self.attacker].is_empty() {
                self.durak = Some(defender);
            } else {
                self.durak = Some(self.attacker);
            }
            return;
        }

        if self.phase != Phase::Taking {
            self.attacker = defender;
        }

        self.phase = Phase::Attack;
        self.max_attacks = HAND_SIZE.min(self.hands[1 - self.attacker].len());
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Attack(card) => {
                self.hands[self.attacker].remove(card);
                self.table[self.table_len] = (card, None);
                self.table_len += 1;
                if self.phase != Phase::Taking {
                    self.phase = Phase::Defend;
                }
            }
            Action::Defend(card) => {
                let defender = 1 - self.attacker;
                self.hands[defender].remove(card);
                self.table[self.table_len - 1].1 = Some(card);
                self.phase = Phase::Attack;
            }
            Action::Take => {
                self.phase = Phase::Taking;
            }
            Action::End => self.end_bout(),
        }
    }
}
