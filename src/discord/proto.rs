// SPDX-License-Identifier: GPL-3.0-only
//! The bits of Discord's settings protobuf (PreloadedUserSettings) CordCtrl reads and writes: the
//! server folders (field 14) and your status (field 11). A tiny protobuf reader and writer; fields
//! it doesn't know are kept byte for byte, because Discord resets whatever a changed top-level
//! field leaves out.

use base64::Engine;

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub num: u32,
    /// 0 varint, 1 fixed64, 2 bytes, 5 fixed32.
    pub wire: u8,
    /// The value: a varint as u64 (wire 0, 1, 5) or the bytes (wire 2).
    pub int: u64,
    pub bytes: Vec<u8>,
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let byte = *b.get(*i)?;
        *i += 1;
        v |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

pub fn parse(b: &[u8]) -> Option<Vec<Field>> {
    let mut i = 0;
    let mut out = vec![];
    while i < b.len() {
        let key = varint(b, &mut i)?;
        let num = (key >> 3) as u32;
        let wire = (key & 7) as u8;
        let f = match wire {
            0 => Field { num, wire, int: varint(b, &mut i)?, bytes: vec![] },
            1 => {
                let v = u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?);
                i += 8;
                Field { num, wire, int: v, bytes: vec![] }
            }
            2 => {
                let len = varint(b, &mut i)? as usize;
                let v = b.get(i..i + len)?.to_vec();
                i += len;
                Field { num, wire, int: 0, bytes: v }
            }
            5 => {
                let v = u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as u64;
                i += 4;
                Field { num, wire, int: v, bytes: vec![] }
            }
            _ => return None,
        };
        out.push(f);
    }
    Some(out)
}

pub fn encode(fields: &[Field]) -> Vec<u8> {
    let mut out = vec![];
    for f in fields {
        put_varint(&mut out, ((f.num as u64) << 3) | f.wire as u64);
        match f.wire {
            0 => put_varint(&mut out, f.int),
            1 => out.extend_from_slice(&f.int.to_le_bytes()),
            5 => out.extend_from_slice(&(f.int as u32).to_le_bytes()),
            _ => {
                put_varint(&mut out, f.bytes.len() as u64);
                out.extend_from_slice(&f.bytes);
            }
        }
    }
    out
}

fn msg(num: u32, bytes: Vec<u8>) -> Field {
    Field { num, wire: 2, int: 0, bytes }
}

fn string_of(f: &Field) -> String {
    String::from_utf8_lossy(&f.bytes).to_string()
}

/// The value inside a wrapper (StringValue, Int64Value…): its field 1.
fn wrapped(f: &Field) -> Option<Field> {
    parse(&f.bytes)?.into_iter().find(|x| x.num == 1)
}

/// Fixed64 values, packed or one per field.
fn fixed64s(fields: &[Field], num: u32) -> Vec<u64> {
    let mut out = vec![];
    for f in fields.iter().filter(|f| f.num == num) {
        match f.wire {
            1 => out.push(f.int),
            2 => out.extend(f.bytes.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8])))),
            _ => {}
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    /// None: a single server outside any folder.
    pub id: Option<i64>,
    pub name: Option<String>,
    pub color: Option<u32>,
    pub guild_ids: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomStatus {
    pub text: String,
    pub emoji_id: u64,
    pub emoji_name: String,
    pub expires_at_ms: u64,
}

/// What CordCtrl reads from the settings, plus the raw status field to write back.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub folders: Vec<Folder>,
    pub status: Option<String>,
    pub custom_status: Option<CustomStatus>,
    /// The status settings as they came (field 11), to change only what's changed.
    pub raw_status: Vec<Field>,
}

impl Settings {
    /// Your custom status, unless its end has come: Discord keeps an ended one in the settings until an app takes it out.
    pub fn custom_now(&self, now_ms: u64) -> Option<&CustomStatus> {
        self.custom_status.as_ref().filter(|c| c.expires_at_ms == 0 || c.expires_at_ms > now_ms)
    }
}

pub fn decode_b64(s: &str) -> Option<Settings> {
    let b = base64::engine::general_purpose::STANDARD.decode(s).ok()?;
    decode(&b)
}

pub fn decode(b: &[u8]) -> Option<Settings> {
    let top = parse(b)?;
    let mut s = Settings::default();
    for f in &top {
        match (f.num, f.wire) {
            (14, 2) => {
                let gf = parse(&f.bytes).unwrap_or_default();
                for folder in gf.iter().filter(|x| x.num == 1 && x.wire == 2) {
                    let ff = parse(&folder.bytes).unwrap_or_default();
                    let mut fo = Folder { guild_ids: fixed64s(&ff, 1), ..Default::default() };
                    for x in &ff {
                        match x.num {
                            2 => fo.id = wrapped(x).map(|v| v.int as i64),
                            3 => fo.name = wrapped(x).map(|v| string_of(&v)).filter(|n| !n.is_empty()),
                            4 => fo.color = wrapped(x).map(|v| v.int as u32),
                            _ => {}
                        }
                    }
                    s.folders.push(fo);
                }
            }
            (11, 2) => {
                let st = parse(&f.bytes).unwrap_or_default();
                for x in &st {
                    match x.num {
                        1 => s.status = wrapped(x).map(|v| string_of(&v)).filter(|v| !v.is_empty()),
                        2 => {
                            let cs = parse(&x.bytes).unwrap_or_default();
                            let mut c = CustomStatus::default();
                            for y in &cs {
                                match y.num {
                                    1 => c.text = string_of(y),
                                    2 => c.emoji_id = y.int,
                                    3 => c.emoji_name = string_of(y),
                                    4 => c.expires_at_ms = y.int,
                                    _ => {}
                                }
                            }
                            if !c.text.is_empty() || !c.emoji_name.is_empty() || c.emoji_id != 0 {
                                s.custom_status = Some(c);
                            }
                        }
                        _ => {}
                    }
                }
                s.raw_status = st;
            }
            _ => {}
        }
    }
    Some(s)
}

/// The settings change that sets your status and custom status, keeping the status settings'
/// other fields. Base64, ready for PATCH /users/@me/settings-proto/1.
pub fn encode_status(raw: &[Field], status: &str, custom: Option<&CustomStatus>) -> String {
    let mut st: Vec<Field> = raw.iter().filter(|f| f.num != 1 && f.num != 2).cloned().collect();
    st.insert(0, msg(1, encode(&[msg(1, status.as_bytes().to_vec())])));
    if let Some(c) = custom {
        let mut cs = vec![];
        if !c.text.is_empty() {
            cs.push(msg(1, c.text.as_bytes().to_vec()));
        }
        if c.emoji_id != 0 {
            cs.push(Field { num: 2, wire: 1, int: c.emoji_id, bytes: vec![] });
        }
        if !c.emoji_name.is_empty() {
            cs.push(msg(3, c.emoji_name.as_bytes().to_vec()));
        }
        if c.expires_at_ms != 0 {
            cs.push(Field { num: 4, wire: 1, int: c.expires_at_ms, bytes: vec![] });
        }
        cs.push(Field { num: 5, wire: 1, int: super::snowflake::now_ms(), bytes: vec![] });
        st.insert(1, msg(2, encode(&cs)));
    }
    st.sort_by_key(|f| f.num);
    let top = encode(&[msg(11, encode(&st))]);
    base64::engine::general_purpose::STANDARD.encode(top)
}

/// Builds settings with folders and a status (for the mock and tests).
pub fn encode_settings(folders: &[Folder], status: &str) -> String {
    let mut gf = vec![];
    for f in folders {
        let mut ids = vec![];
        for g in &f.guild_ids {
            ids.extend_from_slice(&g.to_le_bytes());
        }
        let mut ff = vec![msg(1, ids)];
        if let Some(id) = f.id {
            ff.push(msg(2, encode(&[Field { num: 1, wire: 0, int: id as u64, bytes: vec![] }])));
        }
        if let Some(n) = &f.name {
            ff.push(msg(3, encode(&[msg(1, n.as_bytes().to_vec())])));
        }
        if let Some(c) = f.color {
            ff.push(msg(4, encode(&[Field { num: 1, wire: 0, int: c as u64, bytes: vec![] }])));
        }
        gf.push(msg(1, encode(&ff)));
    }
    let st = vec![msg(1, encode(&[msg(1, status.as_bytes().to_vec())])), Field { num: 3, wire: 2, int: 0, bytes: encode(&[Field { num: 1, wire: 0, int: 1, bytes: vec![] }]) }];
    let top = encode(&[msg(11, encode(&st)), msg(14, encode(&gf))]);
    base64::engine::general_purpose::STANDARD.encode(top)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_status_round_trip() {
        let folders = vec![
            Folder { id: Some(77), name: Some("Games".into()), color: Some(0x5865F2), guild_ids: vec![1, 2] },
            Folder { id: None, name: None, color: None, guild_ids: vec![3] },
        ];
        let b64 = encode_settings(&folders, "dnd");
        let s = decode_b64(&b64).unwrap();
        assert_eq!(s.folders, folders);
        assert_eq!(s.status.as_deref(), Some("dnd"));
        // Changing the status keeps the other status field (show_current_game, field 3).
        let c = CustomStatus { text: "Out walking".into(), emoji_name: "🌲".into(), ..Default::default() };
        let change = encode_status(&s.raw_status, "idle", Some(&c));
        let s2 = decode_b64(&change).unwrap();
        assert_eq!(s2.status.as_deref(), Some("idle"));
        assert_eq!(s2.custom_status.as_ref().map(|c| c.text.as_str()), Some("Out walking"));
        assert!(s2.raw_status.iter().any(|f| f.num == 3));
        assert!(s2.folders.is_empty());
    }

    #[test]
    fn an_ended_custom_status_counts_no_longer() {
        let with = |end| Settings { custom_status: Some(CustomStatus { text: "Out walking".into(), expires_at_ms: end, ..Default::default() }), ..Default::default() };
        assert!(with(0).custom_now(5_000).is_some());
        assert!(with(5_001).custom_now(5_000).is_some());
        assert!(with(5_000).custom_now(5_000).is_none());
        assert!(Settings::default().custom_now(5_000).is_none());
    }

    #[test]
    fn unpacked_ids_and_garbage() {
        // Non-packed repeated fixed64 is read too.
        let ff = encode(&[Field { num: 1, wire: 1, int: 5, bytes: vec![] }, Field { num: 1, wire: 1, int: 6, bytes: vec![] }]);
        let top = encode(&[msg(14, encode(&[msg(1, ff)]))]);
        assert_eq!(decode(&top).unwrap().folders[0].guild_ids, vec![5, 6]);
        assert!(decode(&[0xFF, 0xFF]).is_none());
    }
}
