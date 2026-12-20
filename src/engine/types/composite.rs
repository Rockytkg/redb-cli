//! Display-only decoders for redb 4.1 built-in compound values. Unknown
//! components or inconsistent lengths fall back to the original hex bytes.
//! Never use reconstructed layouts for comparisons or writing to the database.
use super::{hex, Codec, CODECS};
use std::fmt::Write;

pub(super) enum Layout {
    Scalar(&'static Codec),
    Optional(Box<Layout>),
    Vector(Box<Layout>),
    Array(Box<Layout>, usize),
    Tuple(Vec<Layout>),
}

impl Layout {
    pub(super) fn parse(name: &str, depth: usize) -> Option<Self> {
        if depth > 32 {
            return None;
        }
        let child = |s: &str| Self::parse(s, depth + 1);
        if let Some(s) = name
            .strip_prefix("Option<")
            .and_then(|s| s.strip_suffix('>'))
        {
            return Some(Self::Optional(Box::new(child(s)?)));
        }
        if let Some(s) = name.strip_prefix("Vec<").and_then(|s| s.strip_suffix('>')) {
            return Some(Self::Vector(Box::new(child(s)?)));
        }
        if let Some(s) = name.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let (element, count) = s.rsplit_once(';')?;
            return Some(Self::Array(Box::new(child(element)?), count.parse().ok()?));
        }
        if name != "()" {
            if let Some(s) = name.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
                let mut fields = Vec::new();
                let mut level = 0usize;
                let mut start = 0;
                for (i, byte) in s.bytes().enumerate() {
                    match byte {
                        b'(' | b'[' | b'<' => level += 1,
                        b')' | b']' | b'>' => level = level.checked_sub(1)?,
                        b',' if level == 0 => {
                            fields.push(child(&s[start..i])?);
                            start = i + 1;
                        }
                        _ => {}
                    }
                }
                if start < s.len() {
                    fields.push(child(&s[start..])?);
                }
                return (level == 0 && !fields.is_empty() && fields.len() <= 12)
                    .then_some(Self::Tuple(fields));
            }
        }
        CODECS
            .iter()
            .find(|codec| (codec.name)().name() == name)
            .map(Self::Scalar)
    }

    fn width(&self) -> Option<usize> {
        match self {
            Self::Scalar(codec) => (codec.width)(),
            Self::Optional(element) => element.width()?.checked_add(1),
            Self::Vector(_) => None,
            Self::Array(element, count) => element.width()?.checked_mul(*count),
            Self::Tuple(fields) => fields
                .iter()
                .try_fold(0usize, |n, f| n.checked_add(f.width()?)),
        }
    }

    pub(super) fn format(&self, data: &[u8]) -> Option<String> {
        let mut out = String::new();
        // Bound expansion for zero-width types such as Vec<()>.
        let mut budget = data.len().saturating_add(4096);
        self.render(data, &mut out, &mut budget)?;
        Some(out)
    }

    fn render(&self, mut data: &[u8], out: &mut String, budget: &mut usize) -> Option<()> {
        *budget = budget.checked_sub(1)?;
        if self.width().is_some_and(|len| len != data.len()) {
            return None;
        }
        match self {
            Self::Scalar(codec) => match (codec.name)().name() {
                "&str" | "String" => write!(out, "{:?}", std::str::from_utf8(data).ok()?).ok()?,
                "bool" if !matches!(data, [0] | [1]) => return None,
                "char" => {
                    let ch = char::from_u32(u32::from_le_bytes([data[0], data[1], data[2], 0]))?;
                    write!(out, "{ch:?}").ok()?;
                }
                _ => out.push_str(&(codec.format)(data)),
            },
            Self::Optional(element) => match data.split_first()? {
                (0, tail) if tail.len() == element.width().unwrap_or(0) => out.push_str("None"),
                (1, tail) => {
                    out.push_str("Some(");
                    element.render(tail, out, budget)?;
                    out.push(')');
                }
                _ => return None,
            },
            Self::Tuple(fields) => {
                // Only variable-width fields before the last have length headers.
                let mut lengths = Vec::with_capacity(fields.len());
                for field in &fields[..fields.len() - 1] {
                    lengths.push(match field.width() {
                        Some(width) => width,
                        None => varint(&mut data)?,
                    });
                }
                out.push('(');
                for (i, field) in fields.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    let len = lengths.get(i).copied().unwrap_or(data.len());
                    field.render(take(&mut data, len)?, out, budget)?;
                }
                if fields.len() == 1 {
                    out.push(',');
                }
                out.push(')');
            }
            Self::Array(element, _) | Self::Vector(element) => {
                let count = match self {
                    Self::Array(_, n) => *n,
                    _ => varint(&mut data)?,
                };
                let width = element.width();
                if matches!(element.as_ref(), Self::Scalar(c) if (c.name)().name() == "u8") {
                    if count != data.len() {
                        return None;
                    }
                    out.push_str(&hex(data));
                    return Some(());
                }
                let total = data.len();
                let offsets = if matches!(self, Self::Array(..)) && width.is_none() {
                    Some(take(&mut data, count.checked_mul(4)?)?)
                } else {
                    None
                };
                out.push('[');
                for i in 0..count {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    let len = match (width, offsets) {
                        (Some(n), _) => n,
                        (_, Some(header)) => {
                            let end = u32::from_le_bytes(header[i * 4..i * 4 + 4].try_into().ok()?)
                                as usize;
                            end.checked_sub(total - data.len())?
                        }
                        _ => varint(&mut data)?,
                    };
                    element.render(take(&mut data, len)?, out, budget)?;
                }
                if !data.is_empty() {
                    return None;
                }
                out.push(']');
            }
        }
        Some(())
    }
}

fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, tail) = data.split_at_checked(n)?;
    *data = tail;
    Some(head)
}

fn varint(data: &mut &[u8]) -> Option<usize> {
    Some(match take(data, 1)?[0] {
        254 => u16::from_le_bytes(take(data, 2)?.try_into().ok()?) as usize,
        255 => u32::from_le_bytes(take(data, 4)?.try_into().ok()?) as usize,
        n => n as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use redb::Value;

    #[test]
    fn nested_native_values_and_malformed_lengths() {
        type Native = (Option<&'static str>, Vec<u16>, [&'static str; 2]);
        let layout = Layout::parse(Native::type_name().name(), 0).unwrap();
        let value = (Some("abc"), vec![10, 300], ["中", "文"]);
        let data = Native::as_bytes(&value);
        assert_eq!(
            layout.format(&data).unwrap(),
            r#"(Some("abc"), [10, 300], ["中", "文"])"#
        );
        for i in 0..data.len() {
            assert!(layout.format(&data[..i]).is_none());
        }
        let layout = Layout::parse("Vec<()>", 0).unwrap();
        assert!(layout.format(&[255; 5]).is_none());
    }
}
