# Durak AI

**A parallel imperfect-information game engine for [Durak](https://en.wikipedia.org/wiki/Durak), written in Rust.**

Durak AI plays the two-player, 36-card game without seeing its opponent's hand. It combines Information Set Monte Carlo Tree Search (ISMCTS) with an alpha-beta endgame solver, and picks each move in about 30 ms by default.

| | |
|---|---|
| **89% win rate** | 267 wins, 31 losses and 2 draws in 300 games against a rule-based agent, at 30 ms per move |
| **~600,000 search iterations per second** | across 4 worker threads |
| **~100× the throughput of the Python prototype** | ~26× per thread, before parallelism |

<sub>Measured on an Intel Core i7-1265U. Throughput is averaged over 20 sampled positions with cards left in the talon.</sub>

## Why Durak is hard

Chess engines can see the whole board. In Durak, the opponent's hand and the order of the draw pile are hidden, so a single position stands for a huge number of possible games. At the opening deal, a player faces **475,020 possible opponent hands** before even considering the order of the talon.

The information also changes as the game goes on. Every discard narrows the possibilities, and once the talon is empty the opponent's hand can be deduced exactly. The engine treats these as two different problems:

```mermaid
flowchart TD
    A[Position] --> B{Cards left in talon?}
    B -- Yes --> D[Parallel ISMCTS]
    B -- No --> C[Deduce opponent's hand]
    C --> E[Alpha-beta endgame solver]
    E -- Solved --> F[Game-theoretically optimal move]
    E -- Node or time limit reached --> D
    D --> G[Most-visited move across all trees]
```

## How it works

### Search under uncertainty

Each ISMCTS iteration samples a complete game consistent with the cards the player can see and those already discarded, then searches it in a tree shared by all samples from that worker.

- **Determinization:** hidden cards are reshuffled every iteration, with the face-up trump kept at the bottom of the talon.
- **Availability-aware UCT:** moves are scored by how often they were actually legal, since legal moves differ between samples.
- **Softmax rollouts:** simulated players favour cheap cards and conserve trumps, rather than moving uniformly at random.
- **Truncated evaluation:** rollouts stop after 24 plies and are scored by a logistic function of hand size and trump count.

### Exact endgames

With the talon empty, Durak becomes a perfect-information game. The engine reconstructs the opponent's hand by elimination and solves the position using minimax with alpha-beta pruning and a transposition table that stores only proven exact values.

The solver is limited to 120,000 nodes and half the move's time. If it hits either limit, ISMCTS takes over with the time remaining.

### Built for throughput

- **Bitboard hands:** a hand is one 64-bit integer, so adding, removing and counting cards are single bit operations.
- **Allocation-free game state:** positions, move lists and rollout weights use fixed-size arrays and are copied by value.
- **Root parallelism:** four workers search private trees with independent random seeds, then combine their visit counts. Workers share no tree state, so the search tree needs no locks or atomics.
- **Persistent thread pool:** workers stay alive between moves.

## Engineered by experiment

The design was shaped by building alternatives and keeping what held up:

| Experiment | Outcome |
|---|---|
| One shared tree, with a mutex, then a read-write lock and atomic counters | Replaced by private trees per worker |
| Opponent-card belief tracking | Removed after testing showed no improvement |
| Cached deals between iterations | Reverted after benchmarks showed no measurable speedup |
| Upper and lower bounds in the endgame cache | Reverted in favour of proven exact values |

The commit history follows the engine from a Python prototype to the current Rust version.

## Getting started

You need [Rust](https://rustup.rs) 1.85 or later and Python 3. The Python code has no third-party dependencies.

```bash
git clone https://github.com/NicholasOssine/durak-ai.git
cd durak-ai
cargo build --release --manifest-path rust/Cargo.toml
```

**Play against the engine:**

```bash
python play.py human
```

```text
Trump: AC    Talon: 24
Opponent: 6 cards
Table: empty
Your hand: 6H 6D 7S 7D JC KS
You are attacking.

1. Attack with 6H
2. Attack with 6D
3. Attack with 7S
...
Choose:
```

**Run a 50-game match against the rule-based agent:**

```bash
python play.py          # Rust engine
python play.py python   # Python prototype
```

## Architecture

Python runs the game and terminal interface. The Rust engine runs as a separate process and communicates over a line-based text protocol on standard input and output, so any language can drive it.

```text
move <hand0> <hand1> <discard> <talon_len> <trump_card> <table> <attacker> <phase> <max_attacks> <ms>
```

Hands and discards are sent as bit masks. The engine replies with `a<card>` (attack), `d<card>` (defend), `t` (take) or `e` (end the bout). The request includes both hands, but the search uses only the number of cards in the opponent's.

| Path | Purpose |
|---|---|
| `rust/src/search.rs` | ISMCTS, determinization and root parallelism |
| `rust/src/endgame.rs` | Alpha-beta solver and transposition table |
| `rust/src/engine.rs` | Rules, move generation and state transitions |
| `rust/src/rollout.rs` | Softmax rollout policy |
| `rust/src/hand.rs` | Bitboard hand representation |
| `rust/src/pool.rs` | Persistent thread pool |
| `rust/src/protocol.rs` | Text protocol |
| `play.py` | Terminal interface, match runner and Rust client |
| `engine.py`, `search.py`, `endgame.py`, `rollout.py` | Python prototype |
| `heuristic.py` | Rule-based agent |

## Rules implemented

Two players, a 36-card deck and six-card hands. The holder of the lowest trump attacks first. The attacker can add cards matching any rank on the table, up to six attacks or the defender's hand size at the start of the bout, and can keep adding after the defender decides to take. Passing the attack on (*perevodnoy*) is not supported.
