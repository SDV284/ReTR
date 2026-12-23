//! Интерпретатор подмножества opcode'ов pickle protocol 2.
//!
//! Заголовок RPA — это `zlib`-сжатый pickle-dict
//! `{path: (offset, length[, prefix])}` (RPA-2.0) или
//! `{path: [(offset, length, prefix), ...]}` (RPA-3.x, список сегментов).
//! Реализован стековый интерпретатор достаточного подмножества; неподдерживаемый
//! opcode даёт [`RpaError::UnsupportedHeader`], чтобы «экзотические» архивы не
//! портились молча, а явно отклонялись.
//!
//! Важно: по спецификации pickle `BINUNICODE` — это opcode `'X'` (0x58) с u32-длиной,
//! а `'V'` (0x56) — протокол-0 UNICODE до `\n`; 0x8D — BINUNICODE8 (протокол 4).

use std::collections::HashMap;

use crate::error::RpaError;

/// Значение, восстановленное из pickle.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// `str` (Python 3) — UTF-8.
    Str(String),
    /// `bytes`, а также `str` из Python 2 (`BINSTRING`).
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    /// dict. Храним как Vec пар, чтобы сохранить порядок и не терять дубликаты.
    Dict(Vec<(Value, Value)>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Строка-ключ: `str` напрямую, `bytes` — как lossy-UTF-8 (пути в RPA).
    pub fn as_key(&self) -> Option<String> {
        match self {
            Value::Str(s) => Some(s.clone()),
            Value::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b.as_slice()),
            _ => None,
        }
    }

    pub fn as_tuple(&self) -> Option<&[Value]> {
        match self {
            Value::Tuple(t) => Some(t.as_slice()),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l.as_slice()),
            _ => None,
        }
    }
}

/// Стек-машина pickle.
struct Machine<'a> {
    data: &'a [u8],
    pos: usize,
    stack: Vec<Value>,
    /// Индексы в `stack`, отмеченные opcode'ом MARK.
    marks: Vec<usize>,
    memo: HashMap<u32, Value>,
}

impl<'a> Machine<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            stack: Vec::new(),
            marks: Vec::new(),
            memo: HashMap::new(),
        }
    }

    fn read_byte(&mut self) -> Result<u8, RpaError> {
        let b = *self
            .data
            .get(self.pos)
            .ok_or_else(|| RpaError::Corrupt("pickle: неожиданный конец данных".into()))?;
        self.pos += 1;
        Ok(b)
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], RpaError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| RpaError::Corrupt("pickle: переполнение длины".into()))?;
        if end > self.data.len() {
            return Err(RpaError::Corrupt("pickle: неожиданный конец данных".into()));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, RpaError> {
        self.read_byte()
    }

    fn read_u16_le(&mut self) -> Result<u16, RpaError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32_le(&mut self) -> Result<u32, RpaError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64_le(&mut self) -> Result<u64, RpaError> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_i32_le(&mut self) -> Result<i32, RpaError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f64_be(&mut self) -> Result<f64, RpaError> {
        let b = self.read_bytes(8)?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(b);
        Ok(f64::from_be_bytes(arr))
    }

    /// Читает строку до `\n` (opcode'ы протокола 0: UNICODE/STRING/PUT/GET).
    fn read_line(&mut self) -> Result<&'a [u8], RpaError> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != b'\n' {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return Err(RpaError::Corrupt("pickle: нет перевода строки".into()));
        }
        let slice = &self.data[start..self.pos];
        self.pos += 1; // пропустить '\n'
        Ok(slice)
    }

    fn push(&mut self, v: Value) {
        self.stack.push(v);
    }

    fn pop(&mut self) -> Result<Value, RpaError> {
        self.stack
            .pop()
            .ok_or_else(|| RpaError::Corrupt("pickle: пустой стек".into()))
    }

    fn mark_index(&mut self) -> Result<usize, RpaError> {
        self.marks
            .pop()
            .ok_or_else(|| RpaError::Corrupt("pickle: MARK не найден".into()))
    }

    /// Снимает элементы выше отметки `mark` и возвращает их.
    fn pop_since(&mut self, mark: usize) -> Result<Vec<Value>, RpaError> {
        if mark > self.stack.len() {
            return Err(RpaError::Corrupt(
                "pickle: отметка MARK выходит за пределы стека".into(),
            ));
        }
        Ok(self.stack.split_off(mark))
    }

    /// Малоэндийное знаковое целое из `n` байт (two's complement) для LONG1/LONG4.
    fn long_from_le(bytes: &[u8]) -> Result<i64, RpaError> {
        if bytes.len() > 8 {
            return Err(RpaError::UnsupportedHeader(format!(
                "LONG: {} байт не помещается в i64",
                bytes.len()
            )));
        }
        let mut v: i64 = 0;
        // знак: старший бит последнего байта
        let negative = bytes.last().is_some_and(|b| b & 0x80 != 0);
        for (i, &b) in bytes.iter().enumerate() {
            v |= (b as i64) << (8 * i);
        }
        if negative && bytes.len() < 8 {
            // расширить знак до 64 бит
            v |= !0i64 << (8 * bytes.len());
        }
        Ok(v)
    }

    fn run(&mut self) -> Result<Value, RpaError> {
        loop {
            let op = self.read_byte()?;
            match op {
                0x2E => {
                    // '.' STOP
                    break;
                }
                0x80 => {
                    // PROTO: 1 байт версии
                    self.read_byte()?;
                }
                0x28 => {
                    // '(' MARK
                    self.marks.push(self.stack.len());
                }
                0x4E => self.push(Value::None),        // 'N' NONE
                0x88 => self.push(Value::Bool(true)),  // NEWTRUE
                0x89 => self.push(Value::Bool(false)), // NEWFALSE
                0x4A => {
                    // 'J' BININT
                    let v = self.read_i32_le()? as i64;
                    self.push(Value::Int(v));
                }
                0x4B => {
                    // 'K' BININT1
                    let v = self.read_u8()? as i64;
                    self.push(Value::Int(v));
                }
                0x4D => {
                    // 'M' BININT2
                    let v = self.read_u16_le()? as i64;
                    self.push(Value::Int(v));
                }
                0x8A => {
                    // LONG1
                    let n = self.read_u8()? as usize;
                    let b = self.read_bytes(n)?;
                    self.push(Value::Int(Self::long_from_le(b)?));
                }
                0x8B => {
                    // LONG4
                    let n = self.read_u32_le()? as usize;
                    let b = self.read_bytes(n)?;
                    self.push(Value::Int(Self::long_from_le(b)?));
                }
                0x47 => {
                    // 'G' BINFLOAT
                    let v = self.read_f64_be()?;
                    self.push(Value::Float(v));
                }
                0x54 => {
                    // 'T' BINSTRING (Python2 str -> bytes)
                    let n = self.read_u32_le()? as usize;
                    let b = self.read_bytes(n)?.to_vec();
                    self.push(Value::Bytes(b));
                }
                0x55 => {
                    // 'U' SHORT_BINSTRING
                    let n = self.read_u8()? as usize;
                    let b = self.read_bytes(n)?.to_vec();
                    self.push(Value::Bytes(b));
                }
                0x42 => {
                    // 'B' BINBYTES
                    let n = self.read_u32_le()? as usize;
                    let b = self.read_bytes(n)?.to_vec();
                    self.push(Value::Bytes(b));
                }
                0x43 => {
                    // 'C' SHORT_BINBYTES
                    let n = self.read_u8()? as usize;
                    let b = self.read_bytes(n)?.to_vec();
                    self.push(Value::Bytes(b));
                }
                0x8C => {
                    // SHORT_BINUNICODE
                    let n = self.read_u8()? as usize;
                    let b = self.read_bytes(n)?;
                    let s = String::from_utf8_lossy(b).into_owned();
                    self.push(Value::Str(s));
                }
                0x58 => {
                    // 'X' BINUNICODE (Python3 str, u32 LE длина)
                    let n = self.read_u32_le()? as usize;
                    let b = self.read_bytes(n)?;
                    let s = String::from_utf8_lossy(b).into_owned();
                    self.push(Value::Str(s));
                }
                0x56 => {
                    // 'V' UNICODE (protocol 0, до '\n')
                    let b = self.read_line()?;
                    let s = String::from_utf8_lossy(b).into_owned();
                    self.push(Value::Str(s));
                }
                0x8D => {
                    // BINUNICODE8 (protocol 4, u64 LE длина)
                    let n = self.read_u64_le()? as usize;
                    let b = self.read_bytes(n)?;
                    let s = String::from_utf8_lossy(b).into_owned();
                    self.push(Value::Str(s));
                }
                0x7D => self.push(Value::Dict(Vec::new())), // '}' EMPTY_DICT
                0x5D => self.push(Value::List(Vec::new())), // ']' EMPTY_LIST
                0x29 => self.push(Value::Tuple(Vec::new())), // ')' EMPTY_TUPLE
                0x85 => {
                    // TUPLE1
                    let a = self.pop()?;
                    self.push(Value::Tuple(vec![a]));
                }
                0x86 => {
                    // TUPLE2
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.push(Value::Tuple(vec![a, b]));
                }
                0x87 => {
                    // TUPLE3
                    let c = self.pop()?;
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.push(Value::Tuple(vec![a, b, c]));
                }
                0x74 => {
                    // 't' TUPLE: элементы выше MARK
                    let mark = self.mark_index()?;
                    let items = self.pop_since(mark)?;
                    self.push(Value::Tuple(items));
                }
                0x64 => {
                    // 'd' DICT: пары выше MARK
                    let mark = self.mark_index()?;
                    let items = self.pop_since(mark)?;
                    self.push(Value::Dict(pairs(items)?));
                }
                0x75 => {
                    // 'u' SETITEMS: dict ниже MARK, пары выше
                    let mark = self.mark_index()?;
                    let items = self.pop_since(mark)?;
                    let dict = self
                        .stack
                        .last_mut()
                        .ok_or_else(|| RpaError::Corrupt("pickle: SETITEMS без dict".into()))?;
                    match dict {
                        Value::Dict(map) => map.extend(pairs(items)?),
                        _ => return Err(RpaError::Corrupt("pickle: SETITEMS над не-dict".into())),
                    }
                }
                0x73 => {
                    // 's' SETITEM: value, key, dict на вершине
                    let value = self.pop()?;
                    let key = self.pop()?;
                    let dict = self
                        .stack
                        .last_mut()
                        .ok_or_else(|| RpaError::Corrupt("pickle: SETITEM без dict".into()))?;
                    match dict {
                        Value::Dict(map) => map.push((key, value)),
                        _ => return Err(RpaError::Corrupt("pickle: SETITEM над не-dict".into())),
                    }
                }
                0x6C => {
                    // 'l' LIST
                    let mark = self.mark_index()?;
                    let items = self.pop_since(mark)?;
                    self.push(Value::List(items));
                }
                0x61 => {
                    // 'a' APPEND
                    let value = self.pop()?;
                    let list = self
                        .stack
                        .last_mut()
                        .ok_or_else(|| RpaError::Corrupt("pickle: APPEND без list".into()))?;
                    match list {
                        Value::List(v) => v.push(value),
                        _ => return Err(RpaError::Corrupt("pickle: APPEND над не-list".into())),
                    }
                }
                0x65 => {
                    // 'e' APPENDS
                    let mark = self.mark_index()?;
                    let items = self.pop_since(mark)?;
                    let list = self
                        .stack
                        .last_mut()
                        .ok_or_else(|| RpaError::Corrupt("pickle: APPENDS без list".into()))?;
                    match list {
                        Value::List(v) => v.extend(items),
                        _ => return Err(RpaError::Corrupt("pickle: APPENDS над не-list".into())),
                    }
                }
                0x62 => {
                    // 'b' BUILD: state -> __setstate__. Для dict сливаем, прочее игнорируем.
                    let state = self.pop()?;
                    let top = self
                        .stack
                        .last_mut()
                        .ok_or_else(|| RpaError::Corrupt("pickle: BUILD без объекта".into()))?;
                    if let (Value::Dict(dst), Value::Dict(src)) = (top, state) {
                        dst.extend(src);
                    }
                }
                0x71 => {
                    // 'q' BINPUT
                    let idx = self.read_u8()? as u32;
                    let v = self.stack.last().cloned().ok_or_else(|| {
                        RpaError::Corrupt("pickle: BINPUT на пустом стеке".into())
                    })?;
                    self.memo.insert(idx, v);
                }
                0x72 => {
                    // 'r' LONG_BINPUT
                    let idx = self.read_u32_le()?;
                    let v = self.stack.last().cloned().ok_or_else(|| {
                        RpaError::Corrupt("pickle: LONG_BINPUT на пустом стеке".into())
                    })?;
                    self.memo.insert(idx, v);
                }
                0x68 => {
                    // 'h' BINGET
                    let idx = self.read_u8()? as u32;
                    let v = self.memo_get(idx)?;
                    self.push(v);
                }
                0x6A => {
                    // 'j' LONG_BINGET
                    let idx = self.read_u32_le()?;
                    let v = self.memo_get(idx)?;
                    self.push(v);
                }
                other => {
                    return Err(RpaError::UnsupportedHeader(format!(
                        "opcode 0x{other:02X} на позиции {}",
                        self.pos - 1
                    )));
                }
            }
        }
        self.pop()
    }

    fn memo_get(&self, idx: u32) -> Result<Value, RpaError> {
        self.memo
            .get(&idx)
            .cloned()
            .ok_or_else(|| RpaError::Corrupt(format!("pickle: memo {idx} не найдена")))
    }
}

fn pairs(items: Vec<Value>) -> Result<Vec<(Value, Value)>, RpaError> {
    if items.len() % 2 != 0 {
        return Err(RpaError::Corrupt(
            "pickle: нечётное число элементов для dict".into(),
        ));
    }
    let mut out = Vec::with_capacity(items.len() / 2);
    let mut it = items.into_iter();
    while let Some(k) = it.next() {
        let v = it.next().expect("чётность проверена");
        out.push((k, v));
    }
    Ok(out)
}

/// Разбирает pickle-поток и возвращает корневое значение.
pub fn loads(data: &[u8]) -> Result<Value, RpaError> {
    Machine::new(data).run()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Вспомогательные сборщики pickle-байтов для тестов.
    fn proto2() -> Vec<u8> {
        vec![0x80, 0x02]
    }

    #[test]
    fn parses_ints() {
        let mut d = proto2();
        d.push(0x4B); // BININT1
        d.push(42);
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Int(42));

        let mut d = proto2();
        d.push(0x4D); // BININT2
        d.extend_from_slice(&1000u16.to_le_bytes());
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Int(1000));

        let mut d = proto2();
        d.push(0x4A); // BININT
        d.extend_from_slice(&(-5i32).to_le_bytes());
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Int(-5));
    }

    #[test]
    fn parses_long1_negative() {
        let mut d = proto2();
        d.push(0x8A); // LONG1
        d.push(2); // 2 байта
        d.extend_from_slice(&(-300i16).to_le_bytes());
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Int(-300));
    }

    #[test]
    fn parses_unicode_and_bytes() {
        let mut d = proto2();
        d.push(0x8C); // SHORT_BINUNICODE
        d.push(5);
        d.extend_from_slice(b"hello");
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Str("hello".into()));

        let mut d = proto2();
        d.push(0x43); // SHORT_BINBYTES
        d.push(3);
        d.extend_from_slice(&[1, 2, 3]);
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Bytes(vec![1, 2, 3]));
    }

    #[test]
    fn parses_dict_of_tuples() {
        // { "a": (1, 2), "b": (3, 4, b"px") }
        let mut d = proto2();
        d.push(0x7D); // EMPTY_DICT
        d.push(0x28); // MARK
                      // key "a"
        d.push(0x8C);
        d.push(1);
        d.push(b'a');
        // value (1,2) -> TUPLE2
        d.push(0x4B);
        d.push(1);
        d.push(0x4B);
        d.push(2);
        d.push(0x86);
        // key "b"
        d.push(0x8C);
        d.push(1);
        d.push(b'b');
        // value (3,4,b"px") -> TUPLE3
        d.push(0x4B);
        d.push(3);
        d.push(0x4B);
        d.push(4);
        d.push(0x43);
        d.push(2);
        d.extend_from_slice(b"px");
        d.push(0x87);
        d.push(0x75); // SETITEMS
        d.push(0x2E); // STOP
        let v = loads(&d).unwrap();
        let Value::Dict(map) = &v else {
            panic!("ожидался dict");
        };
        assert_eq!(map.len(), 2);
        assert_eq!(map[0].0, Value::Str("a".into()));
        assert_eq!(map[0].1, Value::Tuple(vec![Value::Int(1), Value::Int(2)]));
        assert_eq!(map[1].0, Value::Str("b".into()));
        let Value::Tuple(t) = &map[1].1 else {
            panic!("ожидался tuple");
        };
        assert_eq!(t.len(), 3);
        assert_eq!(t[2], Value::Bytes(b"px".to_vec()));
    }

    #[test]
    fn parses_binunicode_and_unicode_opcodes() {
        // 'X' BINUNICODE: u32 LE длина + UTF-8 (основной способ записи str в proto 2).
        let mut d = proto2();
        d.push(0x58);
        d.extend_from_slice(&5u32.to_le_bytes());
        d.extend_from_slice(b"hello");
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Str("hello".into()));

        // 'V' UNICODE протокола 0: до '\n'.
        let mut d = proto2();
        d.push(0x56);
        d.extend_from_slice(b"legacy\n");
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Str("legacy".into()));

        // 0x8D BINUNICODE8: u64 LE длина.
        let mut d = proto2();
        d.push(0x8D);
        d.extend_from_slice(&3u64.to_le_bytes());
        d.extend_from_slice(b"abc");
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Str("abc".into()));
    }

    #[test]
    fn parses_list_of_tuples_via_empty_list_append() {
        // Формат индекса RPA-3.x: { "a": [(1, 2, b"") ] } через EMPTY_LIST/APPEND.
        let mut d = proto2();
        d.push(0x7D); // EMPTY_DICT
        d.push(0x28); // MARK
        d.push(0x8C); // key "a"
        d.push(1);
        d.push(b'a');
        d.push(0x5D); // EMPTY_LIST
        d.push(0x4B); // 1
        d.push(1);
        d.push(0x4B); // 2
        d.push(2);
        d.push(0x43); // b""
        d.push(0);
        d.push(0x87); // TUPLE3
        d.push(0x61); // APPEND
        d.push(0x75); // SETITEMS
        d.push(0x2E); // STOP
        let v = loads(&d).unwrap();
        let Value::Dict(map) = &v else {
            panic!("ожидался dict");
        };
        assert_eq!(map.len(), 1);
        let Value::List(segments) = &map[0].1 else {
            panic!("ожидался list сегментов");
        };
        assert_eq!(segments.len(), 1);
        assert_eq!(
            segments[0],
            Value::Tuple(vec![Value::Int(1), Value::Int(2), Value::Bytes(Vec::new())])
        );
    }

    #[test]
    fn memo_put_get() {
        // строка "xy" кладётся в memo 0 и затем достаётся
        let mut d = proto2();
        d.push(0x8C);
        d.push(2);
        d.extend_from_slice(b"xy");
        d.push(0x71); // BINPUT 0
        d.push(0);
        d.push(0x68); // BINGET 0
        d.push(0);
        d.push(0x2E);
        assert_eq!(loads(&d).unwrap(), Value::Str("xy".into()));
    }

    #[test]
    fn unsupported_opcode_errors() {
        let mut d = proto2();
        d.push(0x63); // GLOBAL — не поддерживается
        d.extend_from_slice(b"os\nsystem\n");
        d.push(0x2E);
        let err = loads(&d).unwrap_err();
        assert!(matches!(err, RpaError::UnsupportedHeader(_)));
    }

    #[test]
    fn corrupt_mark_past_stack_len_returns_err_instead_of_panic() {
        // push a, push b, MARK (idx=2), TUPLE2 (stack len becomes 1 < mark 2), TUPLE (pop_since(2)), STOP
        let mut d = proto2();
        d.push(0x4B); // BININT1 1
        d.push(1);
        d.push(0x4B); // BININT1 2
        d.push(2);
        d.push(0x28); // MARK at len=2
        d.push(0x86); // TUPLE2 pops 2 items, pushes 1 -> len=1
        d.push(0x74); // TUPLE calls pop_since(2)
        d.push(0x2E); // STOP
        let err = loads(&d).unwrap_err();
        assert!(matches!(err, RpaError::Corrupt(_)));
    }

    #[test]
    fn binunicode8_huge_length_returns_corrupt_without_overflow_panic() {
        // BINUNICODE8 с длиной u64::MAX не должен паниковать от pos + n overflow
        let mut d = proto2();
        d.push(0x8D); // BINUNICODE8
        d.extend_from_slice(&u64::MAX.to_le_bytes());
        d.push(0x2E);
        let err = loads(&d).unwrap_err();
        assert!(matches!(err, RpaError::Corrupt(_)));
    }
}
