// SPDX-License-Identifier: Apache-2.0
//! The live stream (doc 08 §5): `GET /v1/live?topics=…` as Server-Sent Events. Frames are
//! `ready`, `sync`, `event` and `resync`. [`SseParser`] is the incremental parser;
//! [`crate::Client::live`] opens the stream.

use std::collections::VecDeque;
use std::pin::Pin;

use futures::{Stream, StreamExt};
use serde_json::Value;

use crate::error::{Error, Result};

/// One message of the live stream.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveMessage {
    /// `ready`, `sync`, `event`, `resync` (or `message`).
    pub event: String,
    /// The frame id (`Last-Event-ID` on reconnect).
    pub id: Option<String>,
    /// The JSON payload (`Value::String` when it is not JSON).
    pub data: Value,
}

/// A stream of live messages.
pub type LiveStream = Pin<Box<dyn Stream<Item = Result<LiveMessage>> + Send>>;

/// Incremental SSE parser: push bytes, take whole messages.
#[derive(Debug, Default)]
pub struct SseParser {
    buf: String,
    event: String,
    data: Vec<String>,
    id: Option<String>,
    /// The last id seen.
    pub last_event_id: Option<String>,
}

impl SseParser {
    /// Feed a chunk; returns the messages it completed.
    pub fn push(&mut self, chunk: &str) -> Vec<LiveMessage> {
        self.buf.push_str(chunk);
        let mut out = vec![];
        while let Some(nl) = self.buf.find(['\n', '\r']) {
            let is_cr = self.buf.as_bytes().get(nl) == Some(&b'\r');
            if is_cr && nl + 1 == self.buf.len() {
                break; // maybe the first half of "\r\n"
            }
            let skip = if is_cr && self.buf.as_bytes().get(nl + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
            let line: String = self.buf[..nl].to_string();
            self.buf.drain(..nl + skip);
            if line.is_empty() {
                if !self.data.is_empty() || !self.event.is_empty() {
                    if self.id.is_some() {
                        self.last_event_id.clone_from(&self.id);
                    }
                    let raw = self.data.join("\n");
                    let data = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
                    let event = if self.event.is_empty() {
                        "message".to_string()
                    } else {
                        std::mem::take(&mut self.event)
                    };
                    out.push(LiveMessage {
                        event,
                        id: self.id.take(),
                        data,
                    });
                }
                self.event.clear();
                self.data.clear();
                self.id = None;
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line.split_once(':').map_or((line.as_str(), ""), |(f, v)| {
                (f, v.strip_prefix(' ').unwrap_or(v))
            });
            match field {
                "event" => self.event = value.to_string(),
                "data" => self.data.push(value.to_string()),
                "id" => self.id = Some(value.to_string()),
                _ => {}
            }
        }
        out
    }
}

/// Turn a response body into a stream of messages.
pub(crate) fn stream_of(res: reqwest::Response) -> LiveStream {
    let bytes = res.bytes_stream();
    let state = (
        bytes,
        SseParser::default(),
        VecDeque::<LiveMessage>::new(),
        Vec::<u8>::new(),
    );
    Box::pin(futures::stream::unfold(
        state,
        |(mut bytes, mut parser, mut queue, mut pending)| async move {
            loop {
                if let Some(m) = queue.pop_front() {
                    return Some((Ok(m), (bytes, parser, queue, pending)));
                }
                match bytes.next().await {
                    None => return None,
                    Some(Err(e)) => {
                        return Some((
                            Err(Error::Connection(e.to_string())),
                            (bytes, parser, queue, pending),
                        ));
                    }
                    Some(Ok(chunk)) => {
                        pending.extend_from_slice(&chunk);
                        // decode only whole UTF-8 sequences; keep a split code point for the next chunk
                        let valid = match std::str::from_utf8(&pending) {
                            Ok(_) => pending.len(),
                            Err(e) => e.valid_up_to(),
                        };
                        let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
                        pending.drain(..valid);
                        queue.extend(parser.push(&text));
                    }
                }
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_split_frames_comments_and_crlf() {
        let mut p = SseParser::default();
        assert!(
            p.push("event: ready\ndata: {\"topics\":[\"account\"]}\n")
                .is_empty()
        );
        let a = p.push("\n:keep-alive\n\nevent: sync\nid: 7\r\ndata: {\"a\":1}\r\n\r");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].event, "ready");
        assert_eq!(a[0].data["topics"][0], "account");
        let b = p.push("\nevent: event\nid: 8\ndata: line1\ndata: line2\n\n");
        assert_eq!(b.len(), 2);
        assert_eq!(
            (b[0].event.as_str(), b[0].id.as_deref()),
            ("sync", Some("7"))
        );
        assert_eq!(b[0].data["a"], 1);
        assert_eq!(b[1].data, Value::String("line1\nline2".into()));
        assert_eq!(p.last_event_id.as_deref(), Some("8"));
    }
}
