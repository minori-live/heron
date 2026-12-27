//! Tagged native release discovery, content verification and platform handoff.
mod feed;
mod install;

pub use feed::{Asset, Failure, Offer, Ready, Transfer, channel, check, download, platform};
pub use install::handoff;
pub use semver::Version;
