//! The threads of a sheet: jobs in, results out in the order of the jobs.

use std::collections::VecDeque;
use std::io::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

/// Threads of the default options, when the machine has as many.
const DEFAULT_THREADS: usize = 4;
/// Most threads of one run, whatever the options say.
const MAX_THREADS: usize = 64;

/// 4 threads, or the number of processors when that is smaller.
pub(super) fn default_threads() -> usize {
    let processors = thread::available_parallelism().map_or(1, usize::from);
    processors.min(DEFAULT_THREADS)
}

/// A job and where its result goes.
type Queued<'a, J, R> = (&'a J, SyncSender<R>);

/// Runs `work` for each job with at most `threads` threads, and gives the results to `each` on the thread of the
/// caller, in the order of the jobs. Not more than twice the threads jobs are ahead of `each`.
///
/// Each thread makes its own `state`. A job that panics has the result of `panicked`, and the run goes on. When the
/// run ends, also with an error of `each`, `stop` is set and no queued job starts.
///
/// # Errors
///
/// The first error of `each`, and an error when the system refuses a thread.
pub(super) fn run<J: Sync, S, R: Send>(
    jobs: &[J],
    threads: usize,
    stop: &AtomicBool,
    state: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &J) -> R + Sync,
    panicked: impl Fn(&J) -> R + Sync,
    each: &mut dyn FnMut(R) -> Result<(), Error>,
) -> Result<(), Error> {
    let threads = threads.min(jobs.len()).clamp(1, MAX_THREADS);
    let ahead = threads.saturating_mul(2);
    thread::scope(|scope| {
        let (sender, queue) = sync_channel::<Queued<'_, J, R>>(ahead);
        let queue = Arc::new(Mutex::new(queue));
        let mut workers = Vec::new();
        let mut started = Ok(());
        for _ in 0..threads {
            let queue = Arc::clone(&queue);
            let (state, work, panicked) = (&state, &work, &panicked);
            let worker = move || serve(&queue, stop, state, work, panicked);
            match thread::Builder::new().spawn_scoped(scope, worker) {
                Ok(worker) => workers.push(worker),
                Err(why) => {
                    started = Err(error!("cannot start a thread: {why}"));
                    break;
                }
            }
        }
        let fed = started.and_then(|()| feed(jobs, ahead, &sender, each));
        stop.store(true, Ordering::SeqCst);
        // the threads end when the queue is closed
        drop(sender);
        let mut joined = Ok(());
        for worker in workers {
            if worker.join().is_err() {
                joined = Err(stopped());
            }
        }
        fed.and(joined)
    })
}

fn stopped() -> Error {
    error!("a reader of the models stopped")
}

/// Sends the jobs to the threads and gives their results to `each`, in order.
fn feed<'a, J, R>(
    jobs: &'a [J],
    ahead: usize,
    sender: &SyncSender<Queued<'a, J, R>>,
    each: &mut dyn FnMut(R) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut next = jobs.iter();
    let mut waiting: VecDeque<Receiver<R>> = VecDeque::new();
    loop {
        while waiting.len() < ahead
            && let Some(job) = next.next()
        {
            let (done, result) = sync_channel(1);
            sender.send((job, done)).map_err(|_| stopped())?;
            waiting.push_back(result);
        }
        let Some(result) = waiting.pop_front() else {
            return Ok(());
        };
        each(result.recv().map_err(|_| stopped())?)?;
    }
}

/// Does the jobs of `queue` until it closes.
fn serve<J, S, R>(
    queue: &Mutex<Receiver<Queued<'_, J, R>>>,
    stop: &AtomicBool,
    state: &impl Fn() -> S,
    work: &impl Fn(&mut S, &J) -> R,
    panicked: &impl Fn(&J) -> R,
) {
    let mut kept = None;
    loop {
        // the lock is free again before the job starts
        let queued = queue.lock().ok().and_then(|queue| queue.recv().ok());
        let Some((job, done)) = queued else {
            return;
        };
        if stop.load(Ordering::SeqCst) {
            continue;
        }
        let result = catch_unwind(AssertUnwindSafe(|| {
            work(kept.get_or_insert_with(state), job)
        }));
        let result = result.unwrap_or_else(|_| {
            // the job can have left the state half done
            kept = None;
            panicked(job)
        });
        // nobody waits for it after an error of the callback
        let _ = done.send(result);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::run;

    #[test]
    fn a_job_that_panics_has_its_own_result_and_the_rest_goes_on() {
        for threads in [1, 4] {
            let jobs: Vec<u32> = (0..20).collect();
            let mut results = Vec::new();
            run(
                &jobs,
                threads,
                &AtomicBool::new(false),
                || (),
                |(), job| {
                    assert!(*job != 3 && *job != 4, "the job fails");
                    Some(*job)
                },
                |_| None,
                &mut |result| {
                    results.push(result);
                    Ok(())
                },
            )
            .unwrap();
            let expected: Vec<_> = jobs
                .iter()
                .map(|j| (![3, 4].contains(j)).then_some(*j))
                .collect();
            assert_eq!(results, expected, "{threads}");
        }
    }

    #[test]
    fn no_queued_job_runs_after_an_error_of_the_callback() {
        let stop = AtomicBool::new(false);
        let ran = Mutex::new(Vec::new());
        let jobs: Vec<u32> = (0..10).collect();
        let error = run(
            &jobs,
            2,
            &stop,
            || (),
            |(), job| {
                ran.lock().unwrap().push(*job);
                // the two threads stay busy until the run is over
                while *job > 0 && !stop.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
            },
            |_| (),
            &mut |()| Err(std::io::Error::other("stop here")),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "stop here");
        let ran = ran.into_inner().unwrap();
        assert!(ran.iter().all(|job| *job < 3), "{ran:?}");
    }
}
