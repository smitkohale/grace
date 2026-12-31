use axum::{Json, Router, routing::{get, post}};
use serde_json::{Value, json};

#[allow(unused_variables)]
async fn ask(url: &str, key: &str, body: &Value) -> anyhow::Result<String> {
    #[allow(unused_mut)]
    let mut out = String::new();
    #[cfg(any(feature = "ureq-native", feature = "ureq-ring"))]
    {
        use std::io::BufRead;
        #[cfg(feature = "ureq-native")]
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
            .build()
            .into();
        #[cfg(feature = "ureq-ring")]
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        let answer = agent
            .post(url)
            .header("authorization", format!("Bearer {key}"))
            .header("content-type", "application/json")
            .send(body.to_string())?;
        let reader = std::io::BufReader::new(answer.into_body().into_reader());
        for line in reader.lines() {
            out.push_str(&line?);
        }
    }
    Ok(out)
}

#[allow(unused_variables)]
fn secret(name: &str, value: &str) -> anyhow::Result<String> {
    #[cfg(feature = "keys")]
    {
        #[cfg(windows)]
        keyring_core::set_default_store(windows_native_keyring_store::Store::new()?);
        #[cfg(target_os = "macos")]
        keyring_core::set_default_store(apple_native_keyring_store::keychain::Store::new()?);
        #[cfg(target_os = "linux")]
        keyring_core::set_default_store(zbus_secret_service_keyring_store::Store::new()?);
        let entry = keyring_core::Entry::new("grace-probe", name)?;
        entry.set_password(value)?;
        let back = entry.get_password()?;
        entry.delete_credential()?;
        return Ok(back);
    }
    #[allow(unreachable_code)]
    Ok(value.to_string())
}

async fn handler(Json(body): Json<Value>) -> Json<Value> {
    let url = body["url"].as_str().unwrap_or_default().to_string();
    match ask(&url, "k", &body).await {
        Ok(text) => Json(json!({ "text": text })),
        Err(err) => Json(json!({ "error": format!("{err:#}") })),
    }
}

fn main() -> anyhow::Result<()> {
    let re = regex::Regex::new(r"(?i)\bsk-[a-z0-9]{8,}")?;
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "secret") {
        println!("{}", secret("probe", "s3cret")?);
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async move {
        if args.get(1).is_some_and(|a| a == "get") {
            println!("{}", re.replace_all(&ask(&args[2], "k", &json!({})).await?, "x"));
            return Ok(());
        }
        let app = Router::new().route("/api/health", get(|| async { Json(json!({"ok": true})) })).route("/api/ask", post(handler));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        println!("{}", listener.local_addr()?);
        axum::serve(listener, app).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
        Ok(())
    })
}
