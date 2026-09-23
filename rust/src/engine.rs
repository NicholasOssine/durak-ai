use crate::cards::{Card, DECK_SIZE, beats, rank, suit};
use crate::hand::Hand;
use rand::rngs::SmallRng;
use rand::seq::SliceRandom;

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
    pub fn new(rng: &mut SmallRng) -> Durak {
        let mut deck: Vec<Card> = (0..DECK_SIZE as Card).collect();
        deck.shuffle(rng);

        let mut first_hand = deck[0..HAND_SIZE].to_vec();
        let mut second_hand = deck[HAND_SIZE..2 * HAND_SIZE].to_vec();
        first_hand.sort();
        second_hand.sort();

        let hands = [Hand::from_cards(first_hand), Hand::from_cards(second_hand)];
        let mut talon = [0; MAX_TALON];
        talon.copy_from_slice(&deck[2 * HAND_SIZE..]);
        let trump_card = talon[0];
        let trump = suit(trump_card);
        let attacker = first_attacker(&hands, trump);
        let max_attacks = HAND_SIZE.min(hands[1 - attacker].len());

        Durak {
            hands,
            talon,
            talon_len: MAX_TALON,
            trump_card,
            trump,
            attacker,
            table: [(0, None); MAX_TABLE],
            table_len: 0,
            discard: Hand::new(),
            phase: Phase::Attack,
            max_attacks,
            durak: None,
        }
    }

    pub fn get_actions(&self) -> Vec<Action> {
        if self.phase == Phase::Over {
            return Vec::new();
        }

        if self.phase == Phase::Defend {
            let defender = 1 - self.attacker;
            let attack_card = self.table[self.table_len - 1].0;
            let mut actions = Vec::new();

            for card in self.hands[defender].cards() {
                if beats(attack_card, card, self.trump) {
                    actions.push(Action::Defend(card));
                }
            }
            actions.push(Action::Take);
            return actions;
        }

        if self.phase == Phase::Attack && self.table_len == 0 {
            let mut actions = Vec::new();
            for card in self.hands[self.attacker].cards() {
                actions.push(Action::Attack(card));
            }
            return actions;
        }

        let mut actions = Vec::new();
        if self.table_len < self.max_attacks {
            let mut table_ranks = Vec::new();
            for &(attack, defence) in &self.table[..self.table_len] {
                table_ranks.push(rank(attack));
                if let Some(card) = defence {
                    table_ranks.push(rank(card));
                }
            }

            for card in self.hands[self.attacker].cards() {
                if table_ranks.contains(&rank(card)) {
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

fn first_attacker(hands: &[Hand; 2], trump: u8) -> usize {
    let mut best_player = 0;
    let mut best_trump = None;

    for player in 0..2 {
        for card in hands[player].cards() {
            if suit(card) == trump && (best_trump.is_none() || card < best_trump.unwrap()) {
                best_trump = Some(card);
                best_player = player;
            }
        }
    }

    best_player
}
