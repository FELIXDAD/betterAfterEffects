//! BAE: the reading and writing of structs, once for all of them.
//!
//! What `serde_derive` writes for a struct is a loop of its own for every struct and every
//! kind of input. Here the struct is a table (names, places, what a missing field gets) and
//! the loop is one per kind of input. The order of things and every error text are those of
//! the code it stands for.

use crate::de::{
    Deserializer, DeserializeSeed, Error, Expected, IgnoredAny, MapAccess, SeqAccess, Unexpected,
    Visitor,
};
use crate::lib::fmt::{self, Debug, Display};
use crate::lib::*;
use crate::ser::SerializeStruct;
use crate::Deserialize;

use std::mem;
pub use std::mem::{offset_of, size_of};

type Place = *mut u8;

/// The size of `T`, which `fill` below has room for only up to this alignment.
pub const fn sized<T>() -> usize {
    assert!(mem::align_of::<T>() <= 16);
    mem::size_of::<T>()
}

/// # Safety
/// `F` is an enum of `u16` that has `place`.
#[inline(always)]
pub unsafe fn transmute_place<F>(place: u16) -> F {
    const { assert!(mem::size_of::<F>() == 2) };
    mem::transmute_copy(&place)
}

/// Names of fields or variants, read as their place in the list.
pub struct Names {
    /// Every name, the other names of a field next to its own.
    pub names: &'static [&'static str],
    /// The place each name stands for; empty: its own.
    pub places: &'static [u16],
    /// How many places there are.
    pub count: u16,
    /// The place of a name that is not there; `None`: that is an error.
    pub other: Option<u16>,
    pub variants: bool,
}

struct Index(&'static Names);

impl Expected for Index {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let kind = if self.0.variants { "variant" } else { "field" };
        write!(f, "{} index 0 <= i < {}", kind, self.0.count)
    }
}

impl Names {
    /// `next`: the name to try first, as names mostly come in their order.
    #[inline]
    fn place(&self, name: &[u8], next: u16) -> Option<u16> {
        let i = match self.names.get(usize::from(next)) {
            Some(n) if n.as_bytes() == name => usize::from(next),
            _ => self.names.iter().position(|n| n.as_bytes() == name)?,
        };
        Some(if self.places.is_empty() { i as u16 } else { self.places[i] })
    }

    fn unknown<E: Error>(&self, name: &str) -> E {
        if self.variants {
            E::unknown_variant(name, self.names)
        } else {
            E::unknown_field(name, self.names)
        }
    }
}

/// The names, and which of them is expected.
#[derive(Copy, Clone)]
pub struct Key(pub &'static Names, pub u16);

impl<'de> DeserializeSeed<'de> for Key {
    type Value = u16;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<u16, D::Error> {
        deserializer.deserialize_identifier(self)
    }
}

impl<'de> Visitor<'de> for Key {
    type Value = u16;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if self.0.variants { "variant identifier" } else { "field identifier" })
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<u16, E> {
        if value < u64::from(self.0.count) {
            return Ok(value as u16);
        }
        self.0.other.ok_or_else(|| E::invalid_value(Unexpected::Unsigned(value), &Index(self.0)))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<u16, E> {
        self.0.place(value.as_bytes(), self.1).or(self.0.other).ok_or_else(|| self.0.unknown(value))
    }

    fn visit_bytes<E: Error>(self, value: &[u8]) -> Result<u16, E> {
        self.0
            .place(value, self.1)
            .or(self.0.other)
            .ok_or_else(|| self.0.unknown(&crate::serde_core_private::string::from_utf8_lossy(value)))
    }
}

/// What a field gets that is not in the input.
pub enum Empty {
    /// Its default (`#[serde(default)]`, or a field that is never read).
    Default(unsafe fn(Place)),
    /// `None` for an option, else an error.
    Missing(unsafe fn(&'static str, Place) -> Result<(), Lost>),
    /// What the struct's own default has there.
    Struct,
}

pub struct Field {
    /// Its name, as a place in `Struct::names`.
    pub name: u16,
    pub offset: usize,
    pub size: usize,
    pub empty: Empty,
    pub drop: Option<unsafe fn(Place)>,
}

pub struct Struct {
    pub names: Names,
    /// Those that are read first, in their order, then the others.
    pub fields: &'static [Field],
    /// "struct Name", or all of the text where the type gives its own.
    pub expecting: &'static str,
    pub own_text: bool,
    /// The struct's own default, and the struct's size.
    pub default: Option<unsafe fn(Place)>,
    pub size: usize,
}

/// Why a field that is missing has no value.
pub enum Lost {
    Field,
    Text(String),
}

impl Debug for Lost {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("missing")
    }
}
impl Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("missing")
    }
}
impl std::error::Error for Lost {}

impl Error for Lost {
    fn custom<T: Display>(text: T) -> Self {
        Lost::Text(text.to_string())
    }
    fn missing_field(_: &'static str) -> Self {
        Lost::Field
    }
}

/// `count` fits the marks below.
pub const MOST: usize = 256;

#[derive(Copy, Clone)]
struct Marks([u64; MOST / 64]);

impl Marks {
    fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }
    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
}

pub type FromMap<A, E> = unsafe fn(&mut A, Place) -> Result<(), E>;
pub type FromSeq<A, E> = unsafe fn(&mut A, Place) -> Result<bool, E>;

/// # Safety
/// `place` is for an `F` (here and below).
pub unsafe fn from_map<'de, A: MapAccess<'de>, F: Deserialize<'de>>(
    map: &mut A,
    place: Place,
) -> Result<(), A::Error> {
    place.cast::<F>().write(map.next_value()?);
    Ok(())
}

pub unsafe fn from_seq<'de, A: SeqAccess<'de>, F: Deserialize<'de>>(
    seq: &mut A,
    place: Place,
) -> Result<bool, A::Error> {
    match seq.next_element()? {
        Some(value) => place.cast::<F>().write(value),
        None => return Ok(false),
    }
    Ok(true)
}

pub unsafe fn write_default<F: Default>(place: Place) {
    place.cast::<F>().write(F::default());
}

pub unsafe fn write_missing<'de, F: Deserialize<'de>>(
    name: &'static str,
    place: Place,
) -> Result<(), Lost> {
    place.cast::<F>().write(crate::private::de::missing_field::<F, Lost>(name)?);
    Ok(())
}

unsafe fn drop_at<F>(place: Place) {
    ptr::drop_in_place(place.cast::<F>());
}

pub const fn dropper<F>() -> Option<unsafe fn(Place)> {
    if mem::needs_drop::<F>() {
        Some(drop_at::<F>)
    } else {
        None
    }
}

#[inline(never)]
unsafe fn drop_marked(info: &Struct, marks: &Marks, out: Place) {
    for (i, field) in info.fields.iter().enumerate() {
        if let (true, Some(drop)) = (marks.has(i), field.drop) {
            drop(out.add(field.offset));
        }
    }
}

/// Fills in the fields without a mark. On an error, what was there is dropped and the
/// place of the field it is about returned with it.
#[inline(never)]
unsafe fn fill(info: &Struct, marks: &mut Marks, out: Place, seq: bool) -> Result<(), (usize, Lost)> {
    // The struct's default, if it has one, is made apart, whether something is missing or
    // not (as it always was: it may count or draw a number). The fields that are missing
    // move over from it, the others of it are dropped. (u128: aligned for any field.)
    let mut whole: Vec<u128> = Vec::new();
    if let Some(default) = info.default {
        whole.reserve_exact(info.size / 16 + 1);
        default(whole.as_mut_ptr().cast());
        for (i, field) in info.fields.iter().enumerate() {
            let from = whole.as_mut_ptr().cast::<u8>().add(field.offset);
            if let (false, Empty::Struct) = (marks.has(i), &field.empty) {
                ptr::copy_nonoverlapping(from, out.add(field.offset), field.size);
                marks.set(i);
            } else if let Some(drop) = field.drop {
                drop(from);
            }
        }
    }
    for (i, field) in info.fields.iter().enumerate() {
        if marks.has(i) {
            continue;
        }
        let lost = match field.empty {
            Empty::Default(write) => {
                write(out.add(field.offset));
                Ok(())
            }
            Empty::Missing(write) if !seq => {
                let name = info.names.names[field.name as usize];
                write(name, out.add(field.offset))
            }
            Empty::Missing(_) | Empty::Struct => Err(Lost::Field),
        };
        if let Err(lost) = lost {
            drop_marked(info, marks, out);
            return Err((i, lost));
        }
        marks.set(i);
    }
    Ok(())
}

#[inline(never)]
unsafe fn read_map<'de, A: MapAccess<'de>>(
    map: &mut A,
    info: &'static Struct,
    from: &[FromMap<A, A::Error>],
    out: Place,
) -> Result<(), A::Error> {
    let mut marks = Marks([0; MOST / 64]);
    let mut next = 0;
    let result = loop {
        let i = match map.next_key_seed(Key(&info.names, next)) {
            Ok(Some(i)) => {
                next = i.wrapping_add(1);
                i as usize
            }
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        };
        let read = match from.get(i) {
            Some(_) if marks.has(i) => {
                break Err(A::Error::duplicate_field(info.names.names[info.fields[i].name as usize]))
            }
            Some(read) => read(map, out.add(info.fields[i].offset)).map(|()| marks.set(i)),
            None => map.next_value::<IgnoredAny>().map(drop),
        };
        if let Err(e) = read {
            break Err(e);
        }
    };
    if let Err(e) = result {
        drop_marked(info, &marks, out);
        return Err(e);
    }
    fill(info, &mut marks, out, false).map_err(|(i, lost)| match lost {
        Lost::Field => A::Error::missing_field(info.names.names[info.fields[i].name as usize]),
        Lost::Text(text) => A::Error::custom(text),
    })
}

struct Elements(&'static Struct);

impl Expected for Elements {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.0.expecting)?;
        match self.0.names.count {
            _ if self.0.own_text => Ok(()),
            1 => f.write_str(" with 1 element"),
            n => write!(f, " with {} elements", n),
        }
    }
}

#[inline(never)]
unsafe fn read_seq<'de, A: SeqAccess<'de>>(
    seq: &mut A,
    info: &'static Struct,
    from: &[FromSeq<A, A::Error>],
    out: Place,
) -> Result<(), A::Error> {
    let mut marks = Marks([0; MOST / 64]);
    for (i, read) in from.iter().enumerate() {
        match read(seq, out.add(info.fields[i].offset)) {
            Ok(true) => marks.set(i),
            // (The next ones are asked for too, as before.)
            Ok(false) if matches!(info.fields[i].empty, Empty::Missing(_)) => {
                drop_marked(info, &marks, out);
                return Err(A::Error::invalid_length(i, &Elements(info)));
            }
            Ok(false) => {}
            Err(e) => {
                drop_marked(info, &marks, out);
                return Err(e);
            }
        }
    }
    fill(info, &mut marks, out, true)
        .map_err(|(i, _)| A::Error::invalid_length(i, &Elements(info)))
}

/// # Safety
/// `info` and `from` are those of `T`.
#[inline]
pub unsafe fn map<'de, T, A: MapAccess<'de>>(
    mut map: A,
    info: &'static Struct,
    from: &[FromMap<A, A::Error>],
) -> Result<T, A::Error> {
    let mut out = mem::MaybeUninit::<T>::uninit();
    read_map(&mut map, info, from, out.as_mut_ptr().cast())?;
    Ok(out.assume_init())
}

/// # Safety
/// `info` and `from` are those of `T`.
#[inline]
pub unsafe fn seq<'de, T, A: SeqAccess<'de>>(
    mut seq: A,
    info: &'static Struct,
    from: &[FromSeq<A, A::Error>],
) -> Result<T, A::Error> {
    let mut out = mem::MaybeUninit::<T>::uninit();
    read_seq(&mut seq, info, from, out.as_mut_ptr().cast())?;
    Ok(out.assume_init())
}

/// A field to write: its name, where it is, and whether to leave it out.
pub struct Out {
    pub name: &'static str,
    pub offset: usize,
    pub skip: Option<unsafe fn(*const u8) -> bool>,
}

pub type ToStruct<S, E> = unsafe fn(&mut S, &'static str, *const u8) -> Result<(), E>;

/// # Safety
/// `place` is of an `F`.
pub unsafe fn to_struct<S: SerializeStruct, F: crate::Serialize>(
    state: &mut S,
    name: &'static str,
    place: *const u8,
) -> Result<(), S::Error> {
    state.serialize_field(name, &*place.cast::<F>())
}

/// How many fields are written.
///
/// # Safety
/// `from` is of the struct of `fields`.
#[inline(never)]
pub unsafe fn count(fields: &[Out], from: *const u8) -> usize {
    fields.iter().filter(|f| f.skip.map_or(true, |skip| !skip(from.add(f.offset)))).count()
}

/// # Safety
/// `from` is of the struct of `fields` and `to`.
#[inline(never)]
pub unsafe fn write<S: SerializeStruct>(
    state: &mut S,
    fields: &[Out],
    to: &[ToStruct<S, S::Error>],
    from: *const u8,
) -> Result<(), S::Error> {
    for (field, to) in fields.iter().zip(to) {
        let place = from.add(field.offset);
        if field.skip.map_or(false, |skip| skip(place)) {
            state.skip_field(field.name)?;
        } else {
            to(state, field.name, place)?;
        }
    }
    Ok(())
}
