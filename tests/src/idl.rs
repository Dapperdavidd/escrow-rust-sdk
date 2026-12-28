//! The program's IDL, as types.
//!
//! The IDL is the program's published interface: it is what the program repo
//! promises not to change without a version bump, and what every client is
//! generated from. The conformance suite reads it rather than the program's
//! source, because the source is not what a client has.
//!
//! Only the parts the SDK has to agree with are modelled here. Everything else
//! in the file is left as raw JSON on purpose, so a new section appearing in a
//! future Anchor release does not fail to parse.

use std::fs;
use std::path::PathBuf;

use serde::Deserialize;

/// One vendored IDL.
#[derive(Clone, Debug, Deserialize)]
pub struct Idl {
    /// The deployed program's address.
    pub address: String,
    /// Name, version and the rest.
    pub metadata: Metadata,
    /// Every instruction, in the order the IDL lists them.
    pub instructions: Vec<Instruction>,
    /// Every account type.
    pub accounts: Vec<Named>,
    /// Every event.
    pub events: Vec<Named>,
    /// Every error the program can return.
    pub errors: Vec<IdlError>,
    /// Struct and enum definitions for everything above.
    pub types: Vec<TypeDef>,
}

/// What the IDL says about itself.
#[derive(Clone, Debug, Deserialize)]
pub struct Metadata {
    /// The program's crate name.
    pub name: String,
    /// The program's version, which is what `SUPPORTED_PROGRAM_VERSIONS` names.
    pub version: String,
}

/// One instruction's interface.
#[derive(Clone, Debug, Deserialize)]
pub struct Instruction {
    /// Snake-case name, which is what the discriminator is derived from.
    pub name: String,
    /// The eight bytes that identify it.
    pub discriminator: Vec<u8>,
    /// Its accounts, in the order the program expects them.
    pub accounts: Vec<Account>,
    /// Its arguments, in borsh order.
    #[serde(default)]
    pub args: Vec<Arg>,
}

/// One account in an instruction's list.
#[derive(Clone, Debug, Deserialize)]
pub struct Account {
    /// The field name in the program's `#[derive(Accounts)]` struct.
    pub name: String,
    /// Whether the program requires a signature from it.
    #[serde(default)]
    pub signer: bool,
    /// Whether the program may write to it.
    #[serde(default)]
    pub writable: bool,
    /// Set when the account is at a fixed address, such as the system program.
    #[serde(default)]
    pub address: Option<String>,
}

/// One argument.
#[derive(Clone, Debug, Deserialize)]
pub struct Arg {
    /// The argument's name.
    pub name: String,
    /// Its type, as JSON: a string for a primitive, an object for a `vec` or
    /// an `array`.
    #[serde(rename = "type")]
    pub kind: serde_json::Value,
}

/// Something the IDL identifies by a discriminator: an account or an event.
#[derive(Clone, Debug, Deserialize)]
pub struct Named {
    /// Its name.
    pub name: String,
    /// The eight bytes that identify it.
    pub discriminator: Vec<u8>,
}

/// One error code.
#[derive(Clone, Debug, Deserialize)]
pub struct IdlError {
    /// The number the program returns.
    pub code: u32,
    /// Its name in the program's source.
    pub name: String,
    /// The message the program publishes for it.
    pub msg: String,
}

/// A struct or enum definition.
#[derive(Clone, Debug, Deserialize)]
pub struct TypeDef {
    /// The type's name.
    pub name: String,
    /// Its shape.
    #[serde(rename = "type")]
    pub kind: TypeKind,
}

/// The shape of a defined type.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TypeKind {
    /// A struct, with its fields in borsh order.
    Struct {
        /// Its fields. Absent in the IDL for a unit struct.
        #[serde(default)]
        fields: Vec<Arg>,
    },
    /// An enum, with its variants in declaration order. Borsh writes the
    /// variant's index as one byte, so the order is part of the interface.
    Enum {
        /// Its variants.
        variants: Vec<Variant>,
    },
}

/// One enum variant.
#[derive(Clone, Debug, Deserialize)]
pub struct Variant {
    /// The variant's name.
    pub name: String,
}

impl Idl {
    /// Every vendored IDL, oldest filename first.
    ///
    /// The suite runs against all of them rather than only the newest, because
    /// a compatibility table that claims several program versions has to be
    /// checked against several program versions.
    pub fn all() -> Vec<Self> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../idl");
        let mut paths: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()))
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension()? == "json").then_some(path)
            })
            .collect();
        paths.sort();

        assert!(
            !paths.is_empty(),
            "no vendored IDLs in {}; the SDK has nothing to conform to",
            dir.display()
        );

        paths
            .into_iter()
            .map(|path| {
                let text = fs::read_to_string(&path)
                    .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
                serde_json::from_str(&text)
                    .unwrap_or_else(|error| panic!("parsing {}: {error}", path.display()))
            })
            .collect()
    }

    /// One instruction by its snake-case name.
    pub fn instruction(&self, name: &str) -> &Instruction {
        self.instructions
            .iter()
            .find(|instruction| instruction.name == name)
            .unwrap_or_else(|| {
                panic!(
                    "the {} IDL has no instruction named {name}",
                    self.metadata.version
                )
            })
    }

    /// One defined type by name.
    pub fn type_def(&self, name: &str) -> &TypeDef {
        self.types
            .iter()
            .find(|type_def| type_def.name == name)
            .unwrap_or_else(|| panic!("the {} IDL has no type named {name}", self.metadata.version))
    }

    /// The discriminator the IDL gives for an account type.
    pub fn account_discriminator(&self, name: &str) -> &[u8] {
        &self
            .accounts
            .iter()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("the IDL has no account named {name}"))
            .discriminator
    }

    /// The discriminator the IDL gives for an event.
    pub fn event_discriminator(&self, name: &str) -> &[u8] {
        &self
            .events
            .iter()
            .find(|event| event.name == name)
            .unwrap_or_else(|| panic!("the IDL has no event named {name}"))
            .discriminator
    }
}

impl Instruction {
    /// The account names, in order.
    pub fn account_names(&self) -> Vec<&str> {
        self.accounts
            .iter()
            .map(|account| account.name.as_str())
            .collect()
    }

    /// The argument names, in order.
    pub fn arg_names(&self) -> Vec<&str> {
        self.args.iter().map(|arg| arg.name.as_str()).collect()
    }
}

impl TypeKind {
    /// The field names of a struct, in borsh order.
    pub fn field_names(&self) -> Vec<&str> {
        match self {
            Self::Struct { fields } => fields.iter().map(|field| field.name.as_str()).collect(),
            Self::Enum { .. } => Vec::new(),
        }
    }

    /// The variant names of an enum, in declaration order.
    pub fn variant_names(&self) -> Vec<&str> {
        match self {
            Self::Enum { variants } => variants
                .iter()
                .map(|variant| variant.name.as_str())
                .collect(),
            Self::Struct { .. } => Vec::new(),
        }
    }
}
