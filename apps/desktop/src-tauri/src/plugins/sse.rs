//! SSE（Server-Sent Events）frame 解码器。
//!
//! 只负责 SSE framing：按行拆分、累积 `data` 行、空行派发事件。JSON 解析由调用方负责。

use std::mem;

pub struct SseDecoder {
    /// 未完成的 UTF-8 多字节后缀，等待下一个 chunk 补齐。
    pending: Vec<u8>,
    /// 已解码但尚未按行消费的文本。
    buffer: String,
    /// 当前事件累积的 `data` 行。
    data: Vec<String>,
    /// 是否已检查过流首 BOM；只剥离一次，data 值内部的 BOM 保留。
    bom_checked: bool,
    /// 收到 `[DONE]` 后不再产生事件。
    finished: bool,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self {
            pending: Vec::new(),
            buffer: String::new(),
            data: Vec::new(),
            bom_checked: false,
            finished: false,
        }
    }

    /// 喂入一段字节，返回本次可以派发的完整事件 data。
    ///
    /// 跨 chunk 拆分的多字节字符会留在内部缓冲区，直到后续字节补齐。
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Vec<String> {
        if self.finished {
            return Vec::new();
        }
        self.pending.extend_from_slice(bytes);
        self.decode_pending();
        self.strip_leading_bom();
        self.drain_lines(false)
    }

    /// 流结束时调用：把没有空行收尾的最后一个事件 flush 出来。
    pub fn finish(&mut self) -> Vec<String> {
        if self.finished {
            return Vec::new();
        }
        // 末尾残留的不完整多字节序列按 lossy 收尾，避免吞掉最后一段 data。
        if !self.pending.is_empty() {
            let tail = String::from_utf8_lossy(&self.pending).into_owned();
            self.buffer.push_str(&tail);
            self.pending.clear();
        }
        self.strip_leading_bom();
        let mut events = self.drain_lines(true);
        if !self.finished && !self.data.is_empty() {
            events.push(mem::take(&mut self.data).join("\n"));
        }
        self.finished = true;
        self.buffer.clear();
        events
    }

    /// 把 `pending` 中合法的 UTF-8 前缀追加到 `buffer`，保留不完整的尾部。
    ///
    /// 真正的非法字节（而非截断）会被跳过，避免解码器永久卡住。
    fn decode_pending(&mut self) {
        let mut offset = 0;
        loop {
            match std::str::from_utf8(&self.pending[offset..]) {
                Ok(text) => {
                    self.buffer.push_str(text);
                    offset = self.pending.len();
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    if valid > 0 {
                        let text = std::str::from_utf8(&self.pending[offset..offset + valid])
                            .expect("valid_up_to 之前的前缀已验证");
                        self.buffer.push_str(text);
                        offset += valid;
                    }
                    match error.error_len() {
                        None => break,
                        Some(len) => offset += len,
                    }
                }
            }
        }
        self.pending.drain(..offset);
    }

    /// 流首的 UTF-8 BOM 只剥离一次；BOM 分片时等解码出完整字符后再判断。
    fn strip_leading_bom(&mut self) {
        if self.bom_checked || self.buffer.is_empty() {
            return;
        }
        self.bom_checked = true;
        if let Some(rest) = self.buffer.strip_prefix('\u{feff}') {
            self.buffer = rest.to_string();
        }
    }

    /// 消费 `buffer` 中的完整行并派发事件；`flush_partial` 为 true 时把末尾半行也当作一行。
    fn drain_lines(&mut self, flush_partial: bool) -> Vec<String> {
        let mut events = Vec::new();
        let mut offset = 0;
        while !self.finished {
            let Some((line, consumed)) = next_line(&self.buffer[offset..], flush_partial) else {
                break;
            };
            offset += consumed;
            self.handle_line(line, &mut events);
        }
        if self.finished {
            self.buffer.clear();
            self.pending.clear();
        } else if offset > 0 {
            self.buffer.drain(..offset);
        }
        events
    }

    fn handle_line(&mut self, line: String, events: &mut Vec<String>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                events.push(mem::take(&mut self.data).join("\n"));
            }
            return;
        }
        // 注释行：以 `:` 开头，整行忽略。
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_str(), ""),
        };
        if field != "data" {
            return;
        }
        if value.trim() == "[DONE]" {
            // 先派发 DONE 之前累积的数据，再送出哨兵并结束；后续字节全部丢弃。
            if !self.data.is_empty() {
                events.push(mem::take(&mut self.data).join("\n"));
            }
            events.push("[DONE]".to_string());
            self.finished = true;
            return;
        }
        self.data.push(value.to_string());
    }
}

impl Default for SseDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// 从缓冲区头部取出一行：返回行内容与消费的字节数（含行结束符）。
///
/// 缓冲区以 `\r` 结尾且可能还有后续字节时先等待，避免把跨 chunk 的 CRLF 拆成“行 + 空行”。
fn next_line(buffer: &str, flush_partial: bool) -> Option<(String, usize)> {
    let bytes = buffer.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' => return Some((buffer[..index].to_string(), index + 1)),
            b'\r' => {
                if index + 1 < bytes.len() {
                    let width = if bytes[index + 1] == b'\n' { 2 } else { 1 };
                    return Some((buffer[..index].to_string(), index + width));
                }
                if flush_partial {
                    return Some((buffer[..index].to_string(), index + 1));
                }
                return None;
            }
            _ => {}
        }
    }
    (flush_partial && !buffer.is_empty()).then(|| (buffer.to_string(), buffer.len()))
}

#[cfg(test)]
mod tests {
    use super::SseDecoder;

    #[test]
    fn decodes_event_split_across_chunks() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(br#"data: {"a":"#).is_empty());
        assert!(decoder.push_bytes(br#"1}"#).is_empty());
        assert!(decoder.push_bytes(b"\n").is_empty());
        assert_eq!(decoder.push_bytes(b"\n"), vec![r#"{"a":1}"#.to_string()]);
        assert!(decoder.push_bytes(br#"data: {"b":2}"#).is_empty());
        assert_eq!(decoder.push_bytes(b"\n\n"), vec![r#"{"b":2}"#.to_string()]);
    }

    #[test]
    fn accepts_crlf_and_lf_line_endings() {
        let mut decoder = SseDecoder::new();
        assert_eq!(
            decoder.push_bytes(b"data: one\r\n\r\ndata: two\n\n"),
            vec!["one".to_string(), "two".to_string()]
        );

        // CRLF 被 chunk 边界拆开时不能误判出空行。
        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(b"data: three\r").is_empty());
        assert!(decoder.push_bytes(b"\n").is_empty());
        assert_eq!(decoder.push_bytes(b"\r\n"), vec!["three".to_string()]);
    }

    #[test]
    fn joins_multi_line_data_with_newlines() {
        let mut decoder = SseDecoder::new();
        assert_eq!(
            decoder.push_bytes(b"data: first\ndata: second\n\n"),
            vec!["first\nsecond".to_string()]
        );
        assert_eq!(
            decoder.push_bytes(b"data: a\ndata:\ndata: b\n\n"),
            vec!["a\n\nb".to_string()]
        );
    }

    #[test]
    fn ignores_comments_event_id_and_retry_fields() {
        let mut decoder = SseDecoder::new();
        assert_eq!(
            decoder
                .push_bytes(b": keep-alive\nevent: message\nid: 7\nretry: 3000\ndata: hello\n\n"),
            vec!["hello".to_string()]
        );
        // 注释夹在 data 行之间不打断事件。
        assert_eq!(
            decoder.push_bytes(b": note\ndata: a\n: inside\ndata: b\n\n"),
            vec!["a\nb".to_string()]
        );
        // 没有 data 的空行不产生事件。
        assert!(decoder.push_bytes(b": ping\nevent: done\n\n").is_empty());
        assert!(decoder.push_bytes(b"\n\n").is_empty());
    }

    #[test]
    fn decodes_utf8_split_across_chunks() {
        let mut decoder = SseDecoder::new();
        let bytes = "data: 你好，世界\n\n".as_bytes();
        assert!(decoder.push_bytes(&bytes[..10]).is_empty());
        assert_eq!(
            decoder.push_bytes(&bytes[10..]),
            vec!["你好，世界".to_string()]
        );

        // 4 字节 emoji 分三段到达。
        let bytes = "data: 🚀\n\n".as_bytes();
        assert!(decoder.push_bytes(&bytes[..8]).is_empty());
        assert!(decoder.push_bytes(&bytes[8..9]).is_empty());
        assert_eq!(decoder.push_bytes(&bytes[9..]), vec!["🚀".to_string()]);
    }

    #[test]
    fn strips_a_leading_utf8_bom_only_once() {
        let mut decoder = SseDecoder::new();
        // BOM 跨 chunk 时等补齐后再剥离，不影响首个事件。
        assert!(decoder.push_bytes(&[0xEF]).is_empty());
        assert!(decoder.push_bytes(&[0xBB]).is_empty());
        assert_eq!(
            decoder.push_bytes(b"\xBFdata: hello\n\n"),
            vec!["hello".to_string()]
        );

        // 非流首（data 值内部）的 BOM 属于内容，保留。
        let mut decoder = SseDecoder::new();
        assert_eq!(
            decoder.push_bytes(b"data: \xEF\xBB\xBFhello\n\n"),
            vec!["\u{feff}hello".to_string()]
        );
    }

    #[test]
    fn stops_after_done_sentinel() {
        let mut decoder = SseDecoder::new();
        assert_eq!(
            decoder.push_bytes(b"data: one\n\ndata: [DONE]\n\ndata: two\n\n"),
            vec!["one".to_string(), "[DONE]".to_string()]
        );
        assert!(decoder.push_bytes(b"data: three\n\n").is_empty());
        assert!(decoder.finish().is_empty());

        // 完整行但没有空行收尾的 [DONE] 也立即结束。
        let mut decoder = SseDecoder::new();
        assert_eq!(
            decoder.push_bytes(b"data: [DONE]\n"),
            vec!["[DONE]".to_string()]
        );
        assert!(decoder.finish().is_empty());

        // 行未收尾时不能猜出哨兵，等 finish 补齐后再识别。
        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(b"data: [DONE]").is_empty());
        assert_eq!(decoder.finish(), vec!["[DONE]".to_string()]);
    }

    #[test]
    fn finish_flushes_pending_event() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(b"data: pending").is_empty());
        assert_eq!(decoder.finish(), vec!["pending".to_string()]);
        assert!(decoder.finish().is_empty());

        // 有行结束符但没有空行。
        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(b"data: a\ndata: b\n").is_empty());
        assert_eq!(decoder.finish(), vec!["a\nb".to_string()]);

        // 末尾只有 CR 的未完成行也要 flush。
        let mut decoder = SseDecoder::new();
        assert!(decoder.push_bytes(b"data: tail\r").is_empty());
        assert_eq!(decoder.finish(), vec!["tail".to_string()]);

        // 空流不产生事件。
        let mut decoder = SseDecoder::new();
        assert!(decoder.finish().is_empty());
    }
}
