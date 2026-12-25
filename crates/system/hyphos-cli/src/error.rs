/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// CLI errors and their stable process exit codes.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

pub type Result<T> = core::result::Result<T, Error>;

/* === Structs === */

/* === Enums === */

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid environment configuration: {0}")]
    Environment(#[source] dotenvy::Error),

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Hyphos(#[from] hyphos::Error),

    #[error("{0}")]
    Flash(String),

    #[error("{0}")]
    Build(String),

    #[error("{0}")]
    New(String),

    #[error("{0}")]
    Bench(String),
}

/* === Traits === */

/* === Implementations === */

impl Error {
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Environment(_) | Self::Hyphos(hyphos::Error::InvalidArgument(_)) => 2,
            Self::Io(_) | Self::Json(_) | Self::Hyphos(_) | Self::Flash(_) | Self::Build(_) | Self::New(_) | Self::Bench(_) => 3,
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_failure() {
        assert_eq!(Error::Hyphos(hyphos::Error::InvalidArgument("not rotational")).exit_code(), 2);
        for error in
            [hyphos::Error::NotFound, hyphos::Error::Busy, hyphos::Error::Timeout, hyphos::Error::Unavailable, hyphos::Error::Unsupported]
        {
            assert_eq!(Error::Hyphos(error).exit_code(), 3);
        }
        assert_eq!(Error::Flash("volume".into()).exit_code(), 3);
    }
}
