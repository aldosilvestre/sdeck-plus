//! A dial turned on an OBS source's volume.
//!
//! One turn is a read and a write (`GetInputVolume`, then `SetInputVolume` to the level moved
//! by the step), so the fader follows OBS's own level, whoever moved it last. A spin of the dial
//! is many turns: the caller adds the ones that arrived together into one change per source
//! ([`VolumeDial::apply`] takes that sum), and the connection is kept between turns instead of
//! opening and closing one per tick, which OBS would log every time. Call from a worker, never
//! from the UI thread.
use super::transport::{rejection, Session};
use super::{validate_name, volume_after, ObsConfig};
use serde::{de::IgnoredAny, Deserialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

/// A connection kept for the turns that follow, and the settings it was made with.
struct Open {
    session: Session,
    config: ObsConfig,
    used: Instant,
}

/// Why one turn failed, and whether another connection may try it again.
struct Failure {
    error: io::Error,
    /// Nothing was written to OBS yet, so the same turn cannot happen twice.
    safe_to_retry: bool,
}

/// Moves the faders of OBS inputs for a dial, over one kept connection.
#[derive(Default)]
pub struct VolumeDial {
    open: Option<Open>,
}

impl VolumeDial {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a connection to OBS is being kept.
    pub fn is_connected(&self) -> bool {
        self.open.is_some()
    }

    /// Closes the connection when it has not been used for `idle`.
    pub fn release_if_idle(&mut self, idle: Duration) {
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.used.elapsed() >= idle)
        {
            self.open = None;
        }
    }

    /// Moves each input's volume by its change in decibels, kept inside OBS's range. An input
    /// that is already at the end it moves towards, or whose change is zero, is not written.
    /// Every input is tried even after one fails; the first error is returned. A connection
    /// that OBS closed meanwhile is replaced once, and only when nothing was written yet, so a
    /// turn is never applied twice.
    ///
    /// # Errors
    /// `InvalidInput` for a name OBS cannot hold (before anything is sent), connection,
    /// authentication and protocol errors, and OBS rejecting a request (`NotFound` for an
    /// input it does not know). Never changes anything else in OBS.
    pub fn apply(&mut self, config: &ObsConfig, changes: &BTreeMap<String, f64>) -> io::Result<()> {
        for input in changes.keys() {
            validate_name(input)?;
        }
        let mut first = None;
        for (input, delta) in changes {
            if *delta == 0.0 {
                continue;
            }
            if let Err(error) = self.step(config, input, *delta) {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// The kept connection for `config` and whether it was already open, connecting first when
    /// there is none for these settings.
    fn connection(&mut self, config: &ObsConfig) -> io::Result<(&mut Open, bool)> {
        let reused = self
            .open
            .as_ref()
            .is_some_and(|open| open.config == *config);
        if !reused {
            self.open = Some(Open {
                session: Session::connect(config)?,
                config: config.clone(),
                used: Instant::now(),
            });
        }
        match self.open.as_mut() {
            Some(open) => Ok((open, reused)),
            None => Err(super::transport::protocol_error(
                "OBS connection is missing",
            )),
        }
    }

    fn step(&mut self, config: &ObsConfig, input: &str, delta_db: f64) -> io::Result<()> {
        // At most twice: a connection that was only just made is never retried.
        loop {
            let (open, reused) = self.connection(config)?;
            open.session.rearm();
            open.used = Instant::now();
            let failure = match move_volume(&mut open.session, input, delta_db) {
                Ok(()) => return Ok(()),
                Err(failure) => failure,
            };
            // OBS rejecting a request leaves a sound connection; anything else leaves one
            // that cannot be trusted.
            let rejected = rejection(&failure.error).is_some();
            if !rejected {
                self.open = None;
            }
            if rejected || !reused || !failure.safe_to_retry {
                return Err(failure.error);
            }
        }
    }
}

/// One turn on a ready connection.
fn move_volume(session: &mut Session, input: &str, delta_db: f64) -> Result<(), Failure> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Level {
        input_volume_db: f64,
    }
    let before = |error| Failure {
        error,
        safe_to_retry: true,
    };
    let level: Level = session
        .query("GetInputVolume", json!({"inputName":input}))
        .map_err(before)?;
    let target = volume_after(level.input_volume_db, delta_db);
    // At the end it moves towards: nothing to write.
    if (target - level.input_volume_db).abs() < 1e-9 {
        return Ok(());
    }
    session
        .request::<IgnoredAny>(
            "SetInputVolume",
            json!({"inputName":input,"inputVolumeDb":target}),
        )
        .map(drop)
        .map_err(|error| Failure {
            error,
            safe_to_retry: false,
        })
}
