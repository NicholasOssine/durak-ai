mod cards;
mod endgame;
mod engine;
mod hand;
mod pool;
mod protocol;
mod rollout;
mod search;

use pool::ThreadPool;
use rand::rngs::SmallRng;
use std::io::{self, BufRead, Write};

fn main() {
    let mut rng = rand::make_rng::<SmallRng>();
    let pool = ThreadPool::new(search::THREADS);
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim() == "quit" {
            break;
        }

        writeln!(stdout, "{}", protocol::respond(&line, &mut rng, &pool)).unwrap();
        stdout.flush().unwrap();
    }
}
