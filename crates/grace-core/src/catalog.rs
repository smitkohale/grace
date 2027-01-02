//! What's known about each AI: `catalog/models.toml`, built in (spec §8.6).
//! Data with a source and a date, never a guess.

use crate::ToolId;
use crate::bisect::{Long, Prices};
use crate::timefmt::parse_rfc3339_ms;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;
use toml_edit::{DocumentMut, Item};

const TEXT: &str = include_str!("../../../catalog/models.toml");
/// Facts older than this are marked.
const FRESH_DAYS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoodAt {
    Coding,
    HardProblems,
    LongJobs,
    Everyday,
    QuickJobs,
    Writing,
    Images,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub good_at: Vec<GoodAt>,
    /// Why its maker recommends it, in plain words.
    pub why: String,
    /// How it can be used for free. `None` when it can't.
    pub free: Option<String>,
    /// US dollars for a million tokens in and out.
    pub input: Option<f64>,
    pub output: Option<f64>,
    /// How much it can read at once, in tokens.
    pub context: u64,
    /// The coding tool that runs it.
    pub tool: Option<ToolId>,
    /// Its name in Ollama, when it runs on the person's own computer.
    pub ollama: Option<String>,
    pub download_gb: Option<f64>,
    /// What its maker says it needs.
    memory_gb: Option<f64>,
    pub source: String,
    pub price_source: Option<String>,
    pub free_source: Option<String>,
    pub last_verified: String,
}

impl Entry {
    /// The memory it takes to run it here, in GB: its maker's number, or
    /// Grace's estimate, which is the model itself plus room to work in.
    pub fn needs_gb(&self) -> Option<f64> {
        self.memory_gb
            .or_else(|| Some((self.download_gb? * 1.2 + 2.0).ceil()))
    }

    /// Whether the memory it needs is Grace's estimate.
    pub fn estimated(&self) -> bool {
        self.memory_gb.is_none() && self.download_gb.is_some()
    }

    fn checked_ms(&self) -> Option<i64> {
        parse_rfc3339_ms(&format!("{}T00:00:00Z", self.last_verified))
    }

    /// Whether the facts were read too long ago to rely on.
    pub fn old(&self, now_ms: i64) -> bool {
        self.checked_ms()
            .is_none_or(|checked| now_ms - checked > FRESH_DAYS * 86_400_000)
    }
}

/// What a model costs, in US dollars for a million tokens, when it isn't
/// suggested any more or when long prompts cost more.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Price {
    id: String,
    input: f64,
    output: f64,
    /// Over this many tokens in, the long prices hold.
    long_from: Option<u64>,
    long_input: Option<f64>,
    long_output: Option<f64>,
    source: String,
    last_verified: String,
}

/// What `model` costs, by the exact name a request has for it, or that name
/// without the day it was made. `None` when that isn't known: never a guess.
pub fn prices(model: &str) -> Option<Prices> {
    let named = |id: &str| {
        let rest = model.strip_prefix(id)?;
        let day = rest.strip_prefix('-').unwrap_or(rest);
        let dated = day.len() == 8 && day.bytes().all(|byte| byte.is_ascii_digit());
        (rest.is_empty() || dated).then_some(())
    };
    // To whole millionths of a dollar.
    let money = |dollars: f64| (dollars * 1e6).round() as u64;
    if let Some(price) = PRICES.iter().find(|price| named(&price.id).is_some()) {
        let long = match (price.long_from, price.long_input, price.long_output) {
            (Some(over), Some(input), Some(output)) => Some(Long {
                over,
                input: money(input),
                output: money(output),
            }),
            _ => None,
        };
        return Some(Prices {
            input: money(price.input),
            output: money(price.output),
            long,
        });
    }
    let entry = entries().iter().find(|entry| named(&entry.id).is_some())?;
    Some(Prices {
        input: money(entry.input?),
        output: money(entry.output?),
        long: None,
    })
}

/// TOML as JSON, which serde reads here without another library.
fn json(item: &Item) -> Value {
    match item {
        Item::Value(toml_edit::Value::String(text)) => text.value().as_str().into(),
        Item::Value(toml_edit::Value::Integer(number)) => (*number.value()).into(),
        Item::Value(toml_edit::Value::Float(number)) => (*number.value()).into(),
        Item::Value(toml_edit::Value::Array(list)) => list
            .iter()
            .map(|one| json(&Item::Value(one.clone())))
            .collect(),
        Item::Table(table) => Value::Object(
            table
                .iter()
                .map(|(key, item)| (key.to_string(), json(item)))
                .collect(),
        ),
        // Nothing else is in the catalog; the test says so if that changes.
        _ => Value::Null,
    }
}

fn read<T: DeserializeOwned>(text: &str, list: &str) -> anyhow::Result<Vec<T>> {
    let file: DocumentMut = text.parse()?;
    let tables = file.get(list).and_then(Item::as_array_of_tables);
    let tables = tables.into_iter().flatten();
    tables
        .map(|table| Ok(serde_json::from_value(json(&Item::Table(table.clone())))?))
        .collect()
}

pub fn entries() -> &'static [Entry] {
    static ENTRIES: LazyLock<Vec<Entry>> =
        LazyLock::new(|| read(TEXT, "model").expect("a test reads the catalog"));
    &ENTRIES
}

static PRICES: LazyLock<Vec<Price>> =
    LazyLock::new(|| read(TEXT, "price").expect("a test reads the prices"));

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_fact_has_its_source_and_date() {
        let mut ids = HashSet::new();
        for entry in entries() {
            let id = &entry.id;
            assert!(ids.insert(id), "{id} is there twice");
            for page in [
                Some(&entry.source),
                entry.price_source.as_ref(),
                entry.free_source.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                assert!(page.starts_with("https://"), "{id} has no source");
            }
            assert!(entry.checked_ms().is_some(), "{id} has no date");
            assert!(!entry.good_at.is_empty() && !entry.why.is_empty(), "{id}");
            assert!(entry.context > 0, "{id}");
            // One that runs here says how big it is. Any other has a price.
            assert_eq!(entry.ollama.is_some(), entry.download_gb.is_some(), "{id}");
            assert_eq!(entry.ollama.is_none(), entry.input.is_some(), "{id}");
            assert_eq!(entry.input.is_some(), entry.output.is_some(), "{id}");
            assert!(entry.ollama.is_none() || entry.free.is_some(), "{id}");
        }
        assert!(ids.len() >= 12);
    }

    #[test]
    fn every_price_has_its_source_and_date() {
        let mut ids = HashSet::new();
        for price in PRICES.iter() {
            let id = &price.id;
            assert!(ids.insert(id), "{id} is there twice");
            assert!(price.source.starts_with("https://"), "{id}");
            let day = format!("{}T00:00:00Z", price.last_verified);
            assert!(parse_rfc3339_ms(&day).is_some(), "{id}");
            // A suggested one must cost the same in both places.
            if let Some(entry) = entries().iter().find(|entry| entry.id == *id) {
                let both = (Some(price.input), Some(price.output));
                assert_eq!(both, (entry.input, entry.output), "{id}");
            }
        }
    }

    #[test]
    fn says_what_a_model_costs_only_when_it_knows() {
        let prices = |input, output| {
            Some(Prices {
                input,
                output,
                long: None,
            })
        };
        assert_eq!(
            super::prices("claude-opus-5-6"),
            prices(4_000_000, 20_000_000)
        );
        assert_eq!(
            super::prices("claude-opus-5"),
            prices(5_000_000, 25_000_000)
        );
        let dated = super::prices("claude-haiku-4-5-20251001");
        assert_eq!(dated, prices(1_000_000, 5_000_000));
        let haiku = super::prices("claude-haiku-5-5").unwrap();
        assert_eq!((haiku.input, haiku.output), (100_000, 500_000));
        let long = Long {
            over: 100_000,
            input: 500_000,
            output: 2_500_000,
        };
        assert_eq!(haiku.long, Some(long));
        for unknown in ["claude-opus-5-7", "claude-opus-5-6-fast", "qwen3.5:2b", ""] {
            assert_eq!(super::prices(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn marks_facts_after_60_days() {
        let mut entry = entries()[0].clone();
        entry.last_verified = "2027-01-01".into();
        let day = |text: &str| parse_rfc3339_ms(text).unwrap();
        assert!(!entry.old(day("2027-03-02T00:00:00Z")));
        assert!(entry.old(day("2027-03-03T00:00:00Z")));
    }

    #[test]
    fn says_what_memory_a_model_needs() {
        let of = |id: &str| entries().iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(of("qwen3.5:2b").needs_gb(), Some(6.0));
        assert!(of("qwen3.5:2b").estimated());
        assert_eq!(of("gpt-oss:20b").needs_gb(), Some(16.0));
        assert!(!of("gpt-oss:20b").estimated());
        assert_eq!(of("claude-opus-5-6").needs_gb(), None);
    }
}
