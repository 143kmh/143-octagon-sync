//! RFC 9458 encapsulates RFC 9292 messages. Encryption and encoding use established libraries.
use bhttp::{Message, Mode};
use std::io::Cursor;
pub const PATH: &str = "/api/octagon/desktop-relay";
const TARGET: &str = "/api/octagon/desktop";
const HOST: &str = "143aim.club";
pub const REQUEST: &str = "message/ohttp-req";
pub const RESPONSE: &str = "message/ohttp-res";
const JSON_LIMIT: usize = 1024 * 1024;
pub const REQUEST_LIMIT: usize = JSON_LIMIT + 2048;
pub const RESPONSE_JSON_LIMIT: usize = 128 * 1024;
pub const RESPONSE_LIMIT: usize = RESPONSE_JSON_LIMIT + 2048;
pub const FRESHNESS: u64 = 120;
pub fn now() -> Option<u64> {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|t| t.as_secs())
}
fn encode(m: &Message) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    m.write_bhttp(Mode::KnownLength, &mut body).ok()?;
    Some(body)
}
fn decode(data: &[u8], framing: u8) -> Option<Message> {
    if data.first() != Some(&framing) { return None }
    let mut cursor = Cursor::new(data);
    let m = Message::read_bhttp(&mut cursor).ok()?;
    if cursor.position() != data.len() as u64 || !m.trailer().is_empty() || !m.informational().is_empty() {
        return None;
    }
    Some(m)
}
fn valid_auth(bytes: &[u8]) -> bool {
    bytes.strip_prefix(b"Bearer ").is_some_and(|s|
        s.len() == 64 && s.iter().all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(x)))
}
#[cfg(any(feature = "gui", test))]
pub fn make_request(token: &str, body: &[u8], now: u64) -> Option<Vec<u8>> {
    let auth = format!("Bearer {token}");
    if !valid_auth(auth.as_bytes()) || body.is_empty() || body.len() > JSON_LIMIT { return None }
    let mut m = Message::request(b"POST".to_vec(), b"https".to_vec(), HOST.as_bytes().to_vec(), TARGET.as_bytes().to_vec());
    m.put_header(b"authorization".to_vec(), auth.into_bytes());
    m.put_header(b"content-type".to_vec(), b"application/json".to_vec());
    m.put_header(b"x-143-issued".to_vec(), now.to_string().into_bytes());
    m.write_content(body);
    encode(&m)
}
#[cfg(any(feature = "relay-server", test))]
pub fn request_parts(clear: &[u8], now: u64) -> Option<(String, Vec<u8>)> {
    if clear.len() > REQUEST_LIMIT { return None }
    let msg = decode(clear, 0)?;
    let c = msg.control();
    if c.method()? != b"POST" || c.scheme()? != b"https" || c.authority()? != HOST.as_bytes()
        || c.path()? != TARGET.as_bytes() || msg.header().len() != 3
        || msg.header().get(b"content-type")? != b"application/json"
        || msg.content().is_empty() || msg.content().len() > JSON_LIMIT { return None }
    let auth = msg.header().get(b"authorization")?;
    if !valid_auth(auth) { return None }
    let issued = msg.header().get(b"x-143-issued")?;
    if issued.len() > 12 || !issued.iter().all(u8::is_ascii_digit) { return None }
    if now.abs_diff(std::str::from_utf8(issued).ok()?.parse::<u64>().ok()?) > FRESHNESS { return None }
    Some((std::str::from_utf8(auth).ok()?.to_owned(), msg.content().to_vec()))
}
#[cfg(any(feature = "relay-server", test))]
pub fn make_reply(status: u16, body: &[u8]) -> Option<Vec<u8>> {
    if !(200..=599).contains(&status) || body.len() > RESPONSE_JSON_LIMIT { return None }
    let mut m = Message::response(status.try_into().ok()?);
    m.put_header(b"cache-control".to_vec(), b"no-store".to_vec());
    m.write_content(body);
    encode(&m)
}
#[cfg(any(feature = "gui", test))]
pub fn reply_parts(clear: &[u8]) -> Option<(u16, Vec<u8>)> {
    if clear.len() > RESPONSE_LIMIT { return None }
    let m = decode(clear, 1)?;
    let code = m.control().status()?.code();
    if !(200..=599).contains(&code) || m.content().len() > RESPONSE_JSON_LIMIT { return None }
    Some((code, m.content().to_vec()))
}
