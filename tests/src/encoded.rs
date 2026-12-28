//! A byte sequence built field by field, with the field names kept alongside.
//!
//! This is how the conformance suite checks a layout without reflection. A
//! test writes out the bytes it expects in the order it believes the fields
//! come in; the helper then checks that order against the IDL and the bytes
//! against whatever the SDK produced.
//!
//! Both halves are needed. Walking the IDL to build the expected bytes would
//! be circular: if the IDL reordered two fields the expectation would reorder
//! with it and the mismatch would go unnoticed. Declaring the order in the
//! test and checking it against the IDL separately means the SDK, the test and
//! the IDL all have to agree.

use crate::idl::{Instruction, TypeKind};

/// Field names and their expected bytes, in declaration order.
#[derive(Clone, Debug, Default)]
pub struct Encoded {
    names: Vec<&'static str>,
    bytes: Vec<u8>,
}

impl Encoded {
    /// An empty sequence.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one field.
    pub fn field(mut self, name: &'static str, bytes: impl AsRef<[u8]>) -> Self {
        self.names.push(name);
        self.bytes.extend_from_slice(bytes.as_ref());
        self
    }

    /// The bytes alone.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The names alone.
    pub fn names(&self) -> &[&'static str] {
        &self.names
    }

    /// Checks the declared field order against a struct in the IDL.
    #[track_caller]
    pub fn assert_struct(&self, what: &str, kind: &TypeKind) {
        assert_eq!(
            self.names,
            kind.field_names(),
            "{what}: the fields this test encodes are not the fields the IDL declares, in order"
        );
    }

    /// Checks the declared order against an instruction's arguments, and the
    /// bytes against the instruction data the SDK produced.
    #[track_caller]
    pub fn assert_args(&self, idl: &Instruction, discriminator: &[u8], data: &[u8]) {
        assert_eq!(
            self.names,
            idl.arg_names(),
            "{}: the arguments this test encodes are not the ones the IDL declares, in order",
            idl.name
        );
        assert_eq!(
            &data[..8],
            discriminator,
            "{}: wrong discriminator on the instruction data",
            idl.name
        );
        assert_eq!(
            &data[8..],
            self.bytes(),
            "{}: the argument bytes do not match",
            idl.name
        );
    }
}
