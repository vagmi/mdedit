//! The local time zone, for what a board shows in local time (a sticky note's
//! footer). The model never asks the system: the host sets the offset once
//! (and again if it changes). Until then it is UTC.

use std::sync::atomic::{AtomicI64, Ordering};

static OFFSET_S: AtomicI64 = AtomicI64::new(0);

/// Seconds east of UTC (e.g. +19800 for India).
pub fn set_local_offset(seconds: i64) { OFFSET_S.store(seconds, Ordering::Relaxed); }

/// Seconds east of UTC, as last set.
pub fn local_offset() -> i64 { OFFSET_S.load(Ordering::Relaxed) }
