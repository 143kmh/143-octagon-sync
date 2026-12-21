use crate::{relay_wire as wire, Result};
use reqwest::blocking::Client;
use std::io::Read;
const CONFIG: Option<&str> = option_env!("OCTAGON_RELAY_PUBLIC_CONFIG_HEX");
pub(crate) fn configured() -> bool { CONFIG.is_some_and(|s| !s.is_empty()) }

pub(crate) fn fallback(client: &Client, token: &str, json: &serde_json::Value) -> Result<(u16, Vec<u8>)> {
    let config = CONFIG.filter(|s| (2..=4096).contains(&s.len()))
        .and_then(|s| hex::decode(s).ok()).ok_or("RU fallback public key missing")?;
    ohttp::init();
    let req = ohttp::ClientRequest::from_encoded_config(&config).map_err(|_| "Invalid RU fallback public key")?;
    let now = wire::now().ok_or("Incorrect device clock")?;
    let bytes = serde_json::to_vec(json)?;
    let clear = wire::make_request(token, &bytes, now).ok_or("Unsupported RU fallback request")?;
    let (enc, receiver) = req.encapsulate(&clear).map_err(|_| "RU fallback encryption failed")?;
    if enc.len() > wire::REQUEST_LIMIT { return Err("RU fallback request too large".into()); }
    let res = client.post(format!("https://ru.143aim.club{}", wire::PATH))
        .header(reqwest::header::CONTENT_TYPE, wire::REQUEST).header(reqwest::header::ACCEPT, wire::RESPONSE)
        .body(enc).send().map_err(|_| "RU fallback connection failed")?;
    let status = res.status().as_u16();
    if status != 200 {
        return Err(if status == 429 { "HTTP 429 (RU fallback)" } else { "RU fallback unavailable" }.into());
    }
    if res.headers().get(reqwest::header::CONTENT_TYPE).and_then(|s| s.to_str().ok()) != Some(wire::RESPONSE) {
        return Err("Unrecognized RU fallback reply".into());
    }
    let mut enc = Vec::new();
    res.take((wire::RESPONSE_LIMIT + 1) as u64).read_to_end(&mut enc).map_err(|_| "Incomplete RU fallback reply")?;
    if enc.len() > wire::RESPONSE_LIMIT { return Err("RU fallback reply too large".into()); }
    let clear = receiver.decapsulate(&enc).map_err(|_| "RU fallback reply authentication failed")?;
    wire::reply_parts(&clear).ok_or_else(|| "Invalid protected RU fallback reply".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_relay_config() {
        if std::env::var_os("OCTAGON_ENFORCE_RELAY_KEY").is_none() && !configured() { return; }
        let config = hex::decode(CONFIG.expect("release requires the staged public config")).unwrap();
        assert!(config.len() <= 2048);
        ohttp::init();
        assert!(ohttp::ClientRequest::from_encoded_config(&config).is_ok());
    }
}
