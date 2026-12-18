/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Host warnings as Python `logging` records, under the `hyphos` logger.
//
// Delivering a record takes the GIL and runs the application's handlers, so one thread of its own does that. The Tokio
// threads that log only queue the record: a held GIL or a slow handler never stalls a connection.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
    time::Duration,
};

// Third Party Imports
use log::{Level, LevelFilter, Log, Metadata, Record};
use pyo3::{
    exceptions::PyRuntimeError,
    prelude::*,
    types::{PyCFunction, PyDict, PyTuple},
};
use pyo3_log::{Caching, Logger};

// Local Imports

/* === Constants === */

/// Records waiting for Python; more than this are dropped rather than waited for.
const QUEUE_CAPACITY: usize = 256;

/// How long interpreter exit waits for the queued records.
const EXIT_TIMEOUT: Duration = Duration::from_secs(1);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

struct Queue(SyncSender<Message>);

/* === Enums === */

enum Message {
    Record {
        level: Level,
        target: String,
        text: String,
    },

    /// Ends the delivery thread and, by dropping the sender, tells the waiting interpreter so.
    Stop {
        _done: SyncSender<()>,
    },
}

/* === Traits === */

/* === Implementations === */

impl Log for Queue {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("hyphos")
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let _ = self.0.try_send(Message::Record {
                level: record.level(),
                target: record.target().to_owned(),
                text: record.args().to_string(),
            });
        }
    }

    fn flush(&self) {}
}

/* === Public Functions === */

pub(crate) fn install(py: Python<'_>) -> PyResult<()> {
    let logger = Logger::new(py, Caching::Loggers)?;
    let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
    thread::Builder::new().name("hyphos-logging".into()).spawn(move || deliver(&logger, &receiver))?;
    log::set_boxed_logger(Box::new(Queue(sender.clone()))).map_err(|error| PyRuntimeError::new_err(error.to_string()))?;
    log::set_max_level(LevelFilter::Debug);

    // Runs before `logging`'s own exit hook, which closes the handlers.
    let stop = PyCFunction::new_closure(py, None, None, move |arguments: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
        arguments.py().detach(|| {
            let (done, finished) = sync_channel(0);
            if sender.try_send(Message::Stop { _done: done }).is_ok() {
                let _ = finished.recv_timeout(EXIT_TIMEOUT);
            }
        });
    })?;
    py.import("atexit")?.call_method1("register", (stop,))?;
    Ok(())
}

/* === Private Functions === */

fn deliver(logger: &Logger, messages: &Receiver<Message>) {
    while let Ok(Message::Record { level, target, text }) = messages.recv() {
        logger.log(&Record::builder().level(level).target(&target).args(format_args!("{text}")).build());
    }
}

/* === Tests === */
