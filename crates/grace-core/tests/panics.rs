//! A crash in Grace becomes an error, so one bug never stops everything.

use grace_core::panics::caught;

#[test]
fn a_crash_becomes_a_short_error_that_keeps_no_secret() {
    let err = caught(|| -> anyhow::Result<()> {
        panic!(
            "couldn't cut `export ANTHROPIC_API_KEY sk-ant-api03-AbCdEf0123456789_xyzXYZ-0123456789abcdef`"
        )
    })
    .unwrap_err();
    let text = format!("{err:#}");
    assert!(text.contains("couldn't cut"), "{text}");
    assert!(!text.contains("sk-ant-api03"), "{text}");

    let long = caught(|| -> anyhow::Result<()> { panic!("{}", "x".repeat(5_000)) }).unwrap_err();
    assert!(long.to_string().chars().count() < 300, "kept short");

    // Everything else passes through as it was.
    assert_eq!(caught(|| Ok(7)).unwrap(), 7);
    let plain = caught(|| -> anyhow::Result<()> { anyhow::bail!("a plain error") }).unwrap_err();
    assert_eq!(plain.to_string(), "a plain error");
}
