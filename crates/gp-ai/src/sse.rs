//! Minimal Server-Sent Events parser over a byte stream (UTF-8 safe across chunk boundaries).

use crate::model::AiError;
use futures_util::StreamExt;

#[derive(Debug, PartialEq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    /// Feeds bytes and returns every complete event.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some((end, sep)) = find_boundary(&self.buf) {
            let raw: Vec<u8> = self.buf.drain(..end + sep).collect();
            let text = String::from_utf8_lossy(&raw[..end]);
            let (mut event, mut data) = (None, Vec::new());
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    event = Some(v.trim().to_owned());
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v).to_owned());
                }
            }
            if event.is_some() || !data.is_empty() {
                out.push(SseEvent { event, data: data.join("\n") });
            }
        }
        out
    }
}

/// Position and length of the first blank-line separator (`\n\n` or `\r\n\r\n`).
fn find_boundary(b: &[u8]) -> Option<(usize, usize)> {
    (0..b.len()).find_map(|i| {
        if b[i..].starts_with(b"\r\n\r\n") {
            Some((i, 4))
        } else if b[i..].starts_with(b"\n\n") {
            Some((i, 2))
        } else {
            None
        }
    })
}

/// Reads an SSE response, calling `on` for each event's JSON data until it returns `Ok(true)` (done).
pub async fn for_each_json(resp: reqwest::Response, mut on: impl FnMut(&str, serde_json::Value) -> Result<bool, AiError>) -> Result<(), AiError> {
    let mut parser = SseParser::default();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| AiError::Network(e.to_string()))?;
        for ev in parser.push(&chunk) {
            if ev.data == "[DONE]" {
                return Ok(());
            }
            let v = serde_json::from_str(&ev.data).map_err(|e| AiError::Protocol(format!("{e}: {}", ev.data)))?;
            if on(ev.event.as_deref().unwrap_or(""), v)? {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_split_across_chunks() {
        let mut p = SseParser::default();
        assert!(p.push(b"event: ping\ndata: {\"a\"").is_empty());
        let evs = p.push(b":1}\n\ndata: x\r\n\r\n");
        assert_eq!(evs, vec![SseEvent { event: Some("ping".into()), data: "{\"a\":1}".into() }, SseEvent { event: None, data: "x".into() }]);
    }

    #[test]
    fn utf8_split_in_the_middle_of_a_character() {
        let mut p = SseParser::default();
        let bytes = "data: héllo\n\n".as_bytes();
        let cut = bytes.iter().position(|&b| b == 0xC3).unwrap() + 1;
        assert!(p.push(&bytes[..cut]).is_empty());
        assert_eq!(p.push(&bytes[cut..])[0].data, "héllo");
    }
}
