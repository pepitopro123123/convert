//! `JSON.parse` with JavaScript semantics (IEEE-754 numbers, lone surrogate
//! escapes kept as UTF-16 code units, last duplicate key wins while keeping the
//! first position). Error wording is generic; the TOON oracle excludes malformed
//! JSON message text.

use super::value::{JsString, JsonValue};
use crate::errors::ConvertError;
use indexmap::IndexMap;

pub(super) fn parse_json(text: &str) -> Result<JsonValue, ConvertError> {
    let chars: Vec<char> = text.chars().collect();
    let mut parser = Parser { chars, pos: 0 };
    parser.skip_whitespace();
    let value = parser.parse_value()?;
    parser.skip_whitespace();
    if parser.pos != parser.chars.len() {
        return Err(parser.error());
    }
    Ok(value)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn error(&self) -> ConvertError {
        ConvertError::syntax_error(format!("Unexpected token in JSON at position {}", self.pos))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Result<(), ConvertError> {
        for expected in literal.chars() {
            if self.bump() != Some(expected) {
                return Err(self.error());
            }
        }
        Ok(())
    }

    fn parse_value(&mut self) -> Result<JsonValue, ConvertError> {
        match self.peek() {
            Some('n') => {
                self.expect_literal("null")?;
                Ok(JsonValue::Null)
            }
            Some('t') => {
                self.expect_literal("true")?;
                Ok(JsonValue::Bool(true))
            }
            Some('f') => {
                self.expect_literal("false")?;
                Ok(JsonValue::Bool(false))
            }
            Some('"') => Ok(JsonValue::String(self.parse_string()?)),
            Some('[') => self.parse_array(),
            Some('{') => self.parse_object(),
            Some('-' | '0'..='9') => self.parse_number(),
            _ => Err(self.error()),
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, ConvertError> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        match self.peek() {
            Some('0') => {
                self.pos += 1;
                if matches!(self.peek(), Some('0'..='9')) {
                    return Err(self.error());
                }
            }
            Some('1'..='9') => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error()),
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            let digits_start = self.pos;
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return Err(self.error());
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            let digits_start = self.pos;
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return Err(self.error());
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let number: f64 = text.parse().map_err(|_| self.error())?;
        Ok(JsonValue::Number(number))
    }

    fn parse_string(&mut self) -> Result<JsString, ConvertError> {
        if self.bump() != Some('"') {
            return Err(self.error());
        }
        let mut units: Vec<u16> = Vec::new();
        loop {
            let ch = self.bump().ok_or_else(|| self.error())?;
            match ch {
                '"' => return Ok(JsString::from_units(units)),
                '\\' => {
                    let escaped = self.bump().ok_or_else(|| self.error())?;
                    match escaped {
                        '"' => units.push(0x22),
                        '\\' => units.push(0x5C),
                        '/' => units.push(0x2F),
                        'b' => units.push(0x08),
                        'f' => units.push(0x0C),
                        'n' => units.push(0x0A),
                        'r' => units.push(0x0D),
                        't' => units.push(0x09),
                        'u' => {
                            let mut code: u16 = 0;
                            for _ in 0..4 {
                                let digit = self.bump().ok_or_else(|| self.error())?;
                                let value = digit.to_digit(16).ok_or_else(|| self.error())?;
                                code = (code << 4) | value as u16;
                            }
                            units.push(code);
                        }
                        _ => return Err(self.error()),
                    }
                }
                c if (c as u32) <= 0x1F => return Err(self.error()),
                c => {
                    let mut buffer = [0u16; 2];
                    for unit in c.encode_utf16(&mut buffer) {
                        units.push(*unit);
                    }
                }
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, ConvertError> {
        self.bump();
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.bump();
            return Ok(JsonValue::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.parse_value()?);
            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some(']') => return Ok(JsonValue::Array(items)),
                _ => return Err(self.error()),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, ConvertError> {
        self.bump();
        let mut map: IndexMap<JsString, JsonValue> = IndexMap::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.bump();
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some('"') {
                return Err(self.error());
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.bump() != Some(':') {
                return Err(self.error());
            }
            self.skip_whitespace();
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(JsonValue::Object(map)),
                _ => return Err(self.error()),
            }
        }
    }
}
