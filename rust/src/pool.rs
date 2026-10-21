use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

pub type Task = Box<dyn FnOnce() + Send + 'static>;

pub struct ThreadPool {
    workers: Vec<Sender<Task>>,
    finished: Receiver<()>,
}

impl ThreadPool {
    pub fn new(size: usize) -> ThreadPool {
        let (finished_sender, finished) = channel();
        let mut workers = Vec::new();

        for _ in 0..size {
            let (task_sender, tasks) = channel::<Task>();
            let finished_sender = finished_sender.clone();

            thread::spawn(move || {
                for task in tasks {
                    task();
                    finished_sender.send(()).unwrap();
                }
            });
            workers.push(task_sender);
        }

        ThreadPool { workers, finished }
    }

    pub fn run(&self, tasks: Vec<Task>) {
        assert!(tasks.len() <= self.workers.len());
        let task_count = tasks.len();

        for (worker, task) in self.workers.iter().zip(tasks) {
            worker.send(task).unwrap();
        }
        for _ in 0..task_count {
            self.finished.recv().unwrap();
        }
    }
}
