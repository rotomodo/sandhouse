//! Slug enums: enums whose variants each have a fixed lowercase name (its
//! slug) for URLs, form values, CSS hooks and, mostly, the wire and the
//! database. `slug_enum!` writes each slug once and generates the rest.
//!
//! ```ignore
//! slug_enum! {
//!     /// How pressing a work item is.
//!     #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
//!     #[serde(rename_all = "lowercase")]
//!     pub enum Priority {
//!         Urgent = "urgent" { label: "Urgent" },
//!         #[default]
//!         None = "none" { label: "No priority" },
//!     }
//! }
//! ```
//!
//! That's the enum as written (attributes, derives and doc comments go
//! through as they are), plus:
//!
//! - `Priority::ALL`, every variant in declaration order, as an array;
//! - `slug()`, and `from_slug(&str) -> Option<Self>`;
//! - `label()` when every variant has `{ label: … }`, and `description()`
//!   too when every one has `{ label: …, description: … }`;
//! - `Display`, which writes the slug;
//! - `Slugged`, for code generic over these enums.
//!
//! `from_slug` can be changed by an inner attribute first thing in the
//! macro: `#![from_slug_or_default]` makes it return `Self`, reading an
//! unknown slug as `Default`, and `#![own_from_slug]` leaves it to the enum
//! to write (`PostKind`'s only takes the kinds on offer).
//!
//! The macro doesn't touch serde or sqlx: what goes over the wire and into
//! Postgres is still whatever the enum's own `rename_all` says, which for
//! most is the slug (each module's tests check that). Some enums (`Theme`,
//! `Permission`, the report ones) serialize as their Rust names, and stay
//! that way.
//!
//! Those kept in a `TEXT` column (under a `CHECK` listing their slugs) are
//! listed in `text_column!` at the bottom, with the `server` feature: sqlx
//! reads and writes them as their slugs, so a query takes
//! `visibility AS "visibility: Visibility"` and gets the enum, and a slug
//! it doesn't know fails the query rather than reading as something else.
//! An enum that's a Postgres enum derives `sqlx::Type` instead.

/// An enum with a slug per variant; see the module docs. Made by
/// `slug_enum!`. `from_slug(v.slug())` is always `Some(v)`.
pub trait Slugged: Copy + 'static {
    /// Every variant, in declaration order.
    const ALL: &'static [Self];

    fn slug(self) -> &'static str;

    /// Any variant's slug; unlike some enums' own `from_slug`, never
    /// narrower and never a fallback.
    fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|value| value.slug() == slug)
    }
}

macro_rules! slug_enum {
    // The enum, `ALL`, `slug`, `from_slug`, `Slugged` and `Display`.
    (@base [$($mode:ident)?]
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $slug:literal ),+
        }
    ) => {
        $(#[$meta])*
        $vis enum $name {
            $( $(#[$vmeta])* $variant, )+
        }

        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: [Self; [$($slug),+].len()] = [$(Self::$variant),+];

            pub fn slug(self) -> &'static str {
                match self {
                    $(Self::$variant => $slug,)+
                }
            }

            $crate::slug::slug_enum!(@from_slug [$($mode)?]);
        }

        impl $crate::slug::Slugged for $name {
            const ALL: &'static [Self] = &Self::ALL;

            fn slug(self) -> &'static str {
                Self::slug(self)
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(self.slug())
            }
        }
    };

    (@from_slug []) => {
        pub fn from_slug(slug: &str) -> Option<Self> {
            <Self as $crate::slug::Slugged>::from_slug(slug)
        }
    };
    (@from_slug [from_slug_or_default]) => {
        /// Unknown slugs read as the default, so a value this build doesn't
        /// know never breaks a page.
        pub fn from_slug(slug: &str) -> Self {
            <Self as $crate::slug::Slugged>::from_slug(slug).unwrap_or_default()
        }
    };
    (@from_slug [own_from_slug]) => {};

    // With a label and a description per variant.
    (
        $(#![$mode:ident])?
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $slug:literal {
                label: $label:literal,
                description: $description:literal $(,)?
            } ),+ $(,)?
        }
    ) => {
        $crate::slug::slug_enum! {
            @base [$($mode)?] $(#[$meta])* $vis enum $name { $( $(#[$vmeta])* $variant = $slug ),+ }
        }

        impl $name {
            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)+
                }
            }

            pub fn description(self) -> &'static str {
                match self {
                    $(Self::$variant => $description,)+
                }
            }
        }
    };

    // With a label per variant.
    (
        $(#![$mode:ident])?
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $slug:literal { label: $label:literal $(,)? } ),+ $(,)?
        }
    ) => {
        $crate::slug::slug_enum! {
            @base [$($mode)?] $(#[$meta])* $vis enum $name { $( $(#[$vmeta])* $variant = $slug ),+ }
        }

        impl $name {
            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)+
                }
            }
        }
    };

    // Slugs only.
    (
        $(#![$mode:ident])?
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $slug:literal ),+ $(,)?
        }
    ) => {
        $crate::slug::slug_enum! {
            @base [$($mode)?] $(#[$meta])* $vis enum $name { $( $(#[$vmeta])* $variant = $slug ),+ }
        }
    };
}

pub(crate) use slug_enum;

/// Test helpers for slug enums.
#[cfg(test)]
pub(crate) mod testing {
    use std::fmt::Debug;

    use serde::{Serialize, de::DeserializeOwned};

    use super::Slugged;

    /// Every slug reads back as its variant, slugs are unique, `Display`
    /// writes the slug, and nonsense reads as nothing.
    pub fn round_trips<T: Slugged + PartialEq + Debug + std::fmt::Display>() {
        assert!(!T::ALL.is_empty());
        for (i, value) in T::ALL.iter().enumerate() {
            assert_eq!(T::from_slug(value.slug()), Some(*value), "{value:?}");
            assert_eq!(value.to_string(), value.slug());
            assert!(
                T::ALL[..i].iter().all(|other| other.slug() != value.slug()),
                "{value:?}'s slug is taken"
            );
        }
        assert_eq!(T::from_slug("<not a slug>"), None);
    }

    /// The JSON for each variant is its slug, both ways: for enums whose
    /// serde `rename_all` matches their slugs.
    pub fn serde_is_slug<T: Slugged + PartialEq + Debug + Serialize + DeserializeOwned>() {
        for value in T::ALL {
            let json = format!("\"{}\"", value.slug());
            assert_eq!(serde_json::to_string(value).unwrap(), json, "{value:?}");
            assert_eq!(serde_json::from_str::<T>(&json).unwrap(), *value);
        }
    }

    /// `value` goes over the wire as `json` (a JSON string, quotes and all).
    pub fn serializes_as<T: PartialEq + Debug + Serialize + DeserializeOwned>(
        value: T,
        json: &str,
    ) {
        assert_eq!(serde_json::to_string(&value).unwrap(), json, "{value:?}");
        assert_eq!(serde_json::from_str::<T>(json).unwrap(), value);
    }
}

/// sqlx's `Type`, `Decode` and `Encode` for slug enums kept as `TEXT`:
/// their slugs. Decoding a slug the enum doesn't know is an error, never a
/// fallback.
#[cfg(feature = "server")]
macro_rules! text_column {
    ($($name:path),+ $(,)?) => {$(
        impl ::sqlx::Type<::sqlx::Postgres> for $name {
            fn type_info() -> ::sqlx::postgres::PgTypeInfo {
                <str as ::sqlx::Type<::sqlx::Postgres>>::type_info()
            }

            fn compatible(ty: &::sqlx::postgres::PgTypeInfo) -> bool {
                <str as ::sqlx::Type<::sqlx::Postgres>>::compatible(ty)
            }
        }

        impl ::sqlx::postgres::PgHasArrayType for $name {
            fn array_type_info() -> ::sqlx::postgres::PgTypeInfo {
                <&str as ::sqlx::postgres::PgHasArrayType>::array_type_info()
            }
        }

        impl<'r> ::sqlx::Decode<'r, ::sqlx::Postgres> for $name {
            fn decode(value: ::sqlx::postgres::PgValueRef<'r>) -> Result<Self, ::sqlx::error::BoxDynError> {
                let slug = <&str as ::sqlx::Decode<'r, ::sqlx::Postgres>>::decode(value)?;
                <Self as Slugged>::from_slug(slug)
                    .ok_or_else(|| format!("{slug:?} is no {}", ::core::any::type_name::<Self>()).into())
            }
        }

        impl ::sqlx::Encode<'_, ::sqlx::Postgres> for $name {
            fn encode_by_ref(
                &self,
                buf: &mut ::sqlx::postgres::PgArgumentBuffer,
            ) -> Result<::sqlx::encode::IsNull, ::sqlx::error::BoxDynError> {
                <&str as ::sqlx::Encode<'_, ::sqlx::Postgres>>::encode_by_ref(&Slugged::slug(*self), buf)
            }
        }
    )+};
}

#[cfg(feature = "server")]
text_column!(
    crate::board::JoinPolicy,
    crate::board::Visibility,
    crate::inbox::NoticeKind,
    crate::matching::Member,
    crate::onboarding::Intent,
    crate::token::TokenAccess,
);
