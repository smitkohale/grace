//! Keeping one bug from stopping everything: a crash becomes an error.

use crate::Redactor;
use anyhow::{Result, anyhow};
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// How much of what a crash said an error keeps.
const SAID_CHARS: usize = 200;

/// Runs `work`, turning a crash into an error that says what it said.
///
/// That's redacted and cut short: a crash while cutting text quotes the text,
/// and the text can be a transcript line.
pub fn caught<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|payload| Err(anyhow!("a bug in Grace: {}", said(payload.as_ref()))))
}

fn said(payload: &(dyn Any + Send)) -> String {
    let text = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "an unexpected error".to_string());
    Redactor::default().summary(&text, SAID_CHARS)
}
