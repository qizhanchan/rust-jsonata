//! Small bounded cache of parsed number, integer and date pictures.

use std::cell::RefCell;

use jsonata_format::{DateTimePicture, IntegerPicture, NumberPicture};

const MAX_ENTRIES: usize = 8;

#[derive(Default)]
struct Inner {
    numbers: Vec<(Vec<u8>, NumberPicture)>,
    integers: Vec<(Vec<u8>, IntegerPicture)>,
    dates: Vec<(Option<Vec<u8>>, DateTimePicture)>,
}

/// Parsed-picture cache owned by a session; parsed pictures are reused on
/// later evaluations.
#[derive(Default)]
pub(crate) struct FormatCache {
    inner: RefCell<Inner>,
}

impl FormatCache {
    pub(crate) const fn new() -> Self {
        FormatCache {
            inner: RefCell::new(Inner {
                numbers: Vec::new(),
                integers: Vec::new(),
                dates: Vec::new(),
            }),
        }
    }

    /// Returns the index of the cached default-options number picture,
    /// inserting it if needed.
    pub(crate) fn number_index(
        &self,
        picture: &[u8],
        options: &jsonata_format::NumberOptions,
    ) -> Result<Option<usize>, jsonata_format::Error> {
        if *options != jsonata_format::NumberOptions::default() {
            return Ok(None);
        }
        let mut inner = self.inner.borrow_mut();
        if let Some(i) = inner
            .numbers
            .iter()
            .position(|(key, _)| key.as_slice() == picture)
        {
            return Ok(Some(i));
        }
        let parsed = NumberPicture::parse(picture, options)?;
        if inner.numbers.len() >= MAX_ENTRIES {
            inner.numbers.remove(0);
        }
        inner.numbers.push((picture.to_vec(), parsed));
        Ok(Some(inner.numbers.len().saturating_sub(1)))
    }

    pub(crate) fn with_number<R>(
        &self,
        index: usize,
        f: impl FnOnce(&NumberPicture) -> Result<R, jsonata_format::Error>,
    ) -> Result<R, jsonata_format::Error> {
        let inner = self.inner.borrow();
        let Some((_, pic)) = inner.numbers.get(index) else {
            return Err(jsonata_format::Error {
                code: "U0000",
                value: Vec::new(),
            });
        };
        f(pic)
    }

    pub(crate) fn integer_index(&self, picture: &[u8]) -> Result<usize, jsonata_format::Error> {
        let mut inner = self.inner.borrow_mut();
        if let Some(i) = inner
            .integers
            .iter()
            .position(|(key, _)| key.as_slice() == picture)
        {
            return Ok(i);
        }
        let parsed = IntegerPicture::parse(picture)?;
        if inner.integers.len() >= MAX_ENTRIES {
            inner.integers.remove(0);
        }
        inner.integers.push((picture.to_vec(), parsed));
        Ok(inner.integers.len().saturating_sub(1))
    }

    pub(crate) fn with_integer<R>(
        &self,
        index: usize,
        f: impl FnOnce(&IntegerPicture) -> Result<R, jsonata_format::Error>,
    ) -> Result<R, jsonata_format::Error> {
        let inner = self.inner.borrow();
        let Some((_, pic)) = inner.integers.get(index) else {
            return Err(jsonata_format::Error {
                code: "U0000",
                value: Vec::new(),
            });
        };
        f(pic)
    }

    pub(crate) fn date_index(
        &self,
        picture: Option<&[u8]>,
    ) -> Result<usize, jsonata_format::Error> {
        let mut inner = self.inner.borrow_mut();
        if let Some(i) = inner
            .dates
            .iter()
            .position(|(key, _)| key.as_deref() == picture)
        {
            return Ok(i);
        }
        let parsed = DateTimePicture::parse(picture)?;
        if inner.dates.len() >= MAX_ENTRIES {
            inner.dates.remove(0);
        }
        inner.dates.push((picture.map(<[u8]>::to_vec), parsed));
        Ok(inner.dates.len().saturating_sub(1))
    }

    pub(crate) fn with_date<R>(
        &self,
        index: usize,
        f: impl FnOnce(&DateTimePicture) -> Result<R, jsonata_format::Error>,
    ) -> Result<R, jsonata_format::Error> {
        let inner = self.inner.borrow();
        let Some((_, pic)) = inner.dates.get(index) else {
            return Err(jsonata_format::Error {
                code: "U0000",
                value: Vec::new(),
            });
        };
        f(pic)
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        let inner = self.inner.borrow();
        let key_bytes: usize = inner
            .numbers
            .iter()
            .map(|(k, _)| k.capacity())
            .sum::<usize>()
            + inner
                .integers
                .iter()
                .map(|(k, _)| k.capacity())
                .sum::<usize>()
            + inner
                .dates
                .iter()
                .map(|(k, _)| k.as_ref().map_or(0, Vec::capacity))
                .sum::<usize>();
        key_bytes + (inner.numbers.len() + inner.integers.len() + inner.dates.len()) * 128
    }

    pub(crate) fn shrink(&self, max_bytes: usize) {
        if self.retained_bytes() <= max_bytes {
            return;
        }
        let mut inner = self.inner.borrow_mut();
        inner.numbers.clear();
        inner.integers.clear();
        inner.dates.clear();
    }
}
