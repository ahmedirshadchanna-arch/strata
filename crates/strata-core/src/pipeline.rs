//! Parallel work with in-order results and a hard bound on what is in flight.

use std::collections::BTreeMap;

use crossbeam_channel::bounded;

use crate::{Error, Result};

/// `produce` emits jobs on its own thread, `work` runs on `threads` workers, and
/// `consume` sees results on the calling thread in the order jobs were emitted.
pub fn ordered<J, R, P, W, C>(threads: usize, produce: P, work: W, mut consume: C) -> Result<()>
where
    J: Send,
    R: Send,
    P: FnOnce(&mut dyn FnMut(J) -> Result<()>) -> Result<()> + Send,
    W: Fn(J) -> Result<R> + Sync,
    C: FnMut(R) -> Result<()>,
{
    let threads = threads.max(1);
    let (job_tx, job_rx) = bounded::<(u64, J)>(threads);
    let (result_tx, result_rx) = bounded::<(u64, Result<R>)>(threads);
    let (token_tx, token_rx) = bounded::<()>(threads * 2);

    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let mut next = 0u64;
            produce(&mut |job| {
                token_tx.send(()).map_err(|_| Error::Cancelled)?;
                job_tx.send((next, job)).map_err(|_| Error::Cancelled)?;
                next += 1;
                Ok(())
            })
        });
        for _ in 0..threads {
            let job_rx = job_rx.clone();
            let result_tx = result_tx.clone();
            let work = &work;
            scope.spawn(move || {
                for (i, job) in job_rx {
                    if result_tx.send((i, work(job))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(job_rx);
        drop(result_tx);

        // The receivers move in here so that returning early unblocks every thread.
        let consumed = (move || -> Result<()> {
            let mut waiting = BTreeMap::new();
            let mut next = 0u64;
            for (i, result) in result_rx {
                waiting.insert(i, result);
                while let Some(result) = waiting.remove(&next) {
                    consume(result?)?;
                    next += 1;
                    let _ = token_rx.recv();
                }
            }
            Ok(())
        })();

        let produced = producer
            .join()
            .map_err(|_| Error::other("a worker crashed"))?;
        consumed?;
        produced
    })
}
