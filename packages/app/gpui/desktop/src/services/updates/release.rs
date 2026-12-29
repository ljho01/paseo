//! What the update feed says about a release, and which computers may take it now.
//!
//! The feed is one file for each channel: a manifest and Ed25519 signatures of its text. The
//! rules of the rollout are the ones of `app-update-rollout.ts` in the Electron shell.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use semver::Version;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

const HOUR_MS: f64 = 3_600_000.0;
const CANARY_PERCENT: f64 = 5.0;
const MAX_CANARY_HOURS: f64 = 8.0;
/// A release date this far ahead of the local clock means the clock is wrong, not that the release
/// is new.
const CLOCK_SKEW_TOLERANCE_HOURS: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Channel {
    Stable,
    Nightly,
}

impl Channel {
    pub fn parse(name: &Value) -> Option<Self> {
        match name.as_str() {
            Some("stable") => Some(Self::Stable),
            Some("nightly") => Some(Self::Nightly),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// The app and the channel it is for, so that a signature is no use for another.
    pub identifier: String,
    pub channel: String,
    pub version: String,
    pub url: String,
    pub size: u64,
    /// Of the archive, in Base64.
    pub sha512: String,
    pub release_notes: Option<String>,
    pub release_date: Option<String>,
    pub rollout_hours: Option<f64>,
    pub minimum_system_version: Option<String>,
}

#[derive(Deserialize)]
struct Feed {
    /// JSON as text, because the signatures are of these bytes.
    manifest: String,
    signatures: Vec<String>,
}

/// Reads a feed that one of `keys` signed.
pub fn read(feed: &str, keys: &[Vec<u8>]) -> Result<Release, String> {
    let feed: Feed = serde_json::from_str(feed)
        .map_err(|error| format!("The update feed is not readable: {error}"))?;
    let signed = feed.signatures.iter().any(|signature| {
        let signature = STANDARD.decode(signature).unwrap_or_default();
        keys.iter().any(|key| {
            ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
                .verify(feed.manifest.as_bytes(), &signature)
                .is_ok()
        })
    });
    if !signed {
        return Err("The update feed has no valid signature.".into());
    }
    serde_json::from_str(&feed.manifest)
        .map_err(|error| format!("The update feed is not readable: {error}"))
}

fn version(text: &str) -> Option<Version> {
    let text = text.trim();
    Version::parse(text.strip_prefix('v').unwrap_or(text)).ok()
}

/// False when either is not a version, so that an unknown one never counts as an update.
pub fn is_newer(candidate: &str, baseline: &str) -> bool {
    match (version(candidate), version(baseline)) {
        (Some(candidate), Some(baseline)) => candidate.cmp_precedence(&baseline).is_gt(),
        _ => false,
    }
}

/// Whether `next` directly follows `previous` on the same minor line.
pub fn is_next_patch(previous: &str, next: &str) -> bool {
    match (version(previous), version(next)) {
        (Some(previous), Some(next)) => {
            previous.pre.is_empty()
                && next.pre.is_empty()
                && (next.major, next.minor) == (previous.major, previous.minor)
                && next.patch == previous.patch + 1
        }
        _ => false,
    }
}

/// Compares "15.0" and "26.1.2" by their numbers.
fn system_version(text: &str) -> Vec<u32> {
    let mut parts: Vec<u32> = text
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect();
    parts.resize(3, 0);
    parts
}

impl Release {
    pub fn runs_on(&self, system: &str) -> bool {
        let minimum = self.minimum_system_version.as_deref();
        minimum.is_none_or(|minimum| system_version(system) >= system_version(minimum))
    }

    /// A paced release reaches automatic clients gradually, every other one at once.
    pub fn is_paced(&self, channel: Channel) -> bool {
        channel == Channel::Stable && self.rollout_hours.is_some_and(|hours| hours > 0.0)
    }

    /// Whether the rollout has reached the computer at `bucket`. Whatever cannot be placed on the
    /// curve is let in: bad metadata or a wrong clock must never keep an update away.
    pub fn is_rolled_out(&self, channel: Channel, now: u64, bucket: f64) -> bool {
        let (Some(hours), true) = (self.rollout_hours, self.is_paced(channel)) else {
            return true;
        };
        let date = self.release_date.as_deref().unwrap_or_default();
        let Ok(released) = chrono::DateTime::parse_from_rfc3339(date) else {
            return true;
        };
        let age = (now as f64 - released.timestamp_millis() as f64) / HOUR_MS;
        age < -CLOCK_SKEW_TOLERANCE_HOURS || bucket * 100.0 < admitted_percent(hours, age)
    }
}

/// A canary group first, then a linear ramp to everyone at `hours`.
fn admitted_percent(hours: f64, age: f64) -> f64 {
    let age = age.max(0.0);
    let canary = MAX_CANARY_HOURS.min(hours / 2.0);
    if age >= hours {
        100.0
    } else if age <= canary {
        CANARY_PERCENT
    } else {
        CANARY_PERCENT + (100.0 - CANARY_PERCENT) * (age - canary) / (hours - canary)
    }
}

/// The position of an install in the rollout of one release, from 0 to 1. The version is part of
/// it, so that no install is first for every release.
pub fn bucket(install: &str, version: &str) -> f64 {
    let digest = Sha256::digest(format!("{install}:{version}"));
    let first = u32::from_be_bytes(digest[..4].try_into().expect("four bytes"));
    f64::from(first) / 4_294_967_296.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    fn signed(manifest: &Value, key: &Ed25519KeyPair) -> String {
        let manifest = manifest.to_string();
        let signature = STANDARD.encode(key.sign(manifest.as_bytes()));
        json!({ "manifest": manifest, "signatures": ["AAAA", signature] }).to_string()
    }

    fn manifest() -> Value {
        json!({
            "identifier": "sh.paseo.test", "channel": "stable", "version": "1.2.3",
            "url": "Paseo.zip", "size": 3, "sha512": "abc", "later": true,
        })
    }

    #[test]
    fn only_a_signed_manifest_is_read() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        let keys = [
            other.public_key().as_ref().to_vec(),
            key.public_key().as_ref().to_vec(),
        ];
        let feed = signed(&manifest(), &key);
        let release = read(&feed, &keys).unwrap();
        assert_eq!((release.version.as_str(), release.size), ("1.2.3", 3));
        assert_eq!(release.release_notes, None);

        let refused = "The update feed has no valid signature.";
        assert_eq!(read(&feed, &keys[..1]), Err(refused.into()));
        assert_eq!(read(&feed, &[]), Err(refused.into()));
        assert_eq!(
            read(&feed.replace("1.2.3", "1.2.4"), &keys),
            Err(refused.into())
        );
        assert!(read("<html>", &keys).unwrap_err().contains("not readable"));
        let incomplete = signed(&json!({ "version": "1.2.3" }), &key);
        assert!(read(&incomplete, &keys).unwrap_err().contains("identifier"));
    }

    #[test]
    fn versions_are_ordered_as_releases() {
        for (candidate, baseline) in [
            ("0.10.0", "0.9.9"),
            ("v1.0.1", "1.0.0"),
            ("1.0.0", "1.0.0-nightly.20261224.1"),
            ("1.0.0-nightly.20261224.10", "1.0.0-nightly.20261224.9"),
        ] {
            assert!(is_newer(candidate, baseline), "{candidate} {baseline}");
            assert!(!is_newer(baseline, candidate), "{baseline} {candidate}");
        }
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("1.0.0+2", "1.0.0+1"));
        assert!(!is_newer("next", "1.0.0"));
        assert!(!is_newer("2.0.0", "?"));

        assert!(is_next_patch("1.2.3", "1.2.4"));
        for next in ["1.2.5", "1.3.0", "1.3.4", "1.2.4-nightly.1", "1.2.3"] {
            assert!(!is_next_patch("1.2.3", next), "{next}");
        }
    }

    #[test]
    fn a_release_can_need_a_newer_system() {
        let needs = |version: &str| Release {
            minimum_system_version: Some(version.into()),
            ..Release::default()
        };
        assert!(Release::default().runs_on("15.0"));
        assert!(needs("15.0").runs_on("15.0.1"));
        assert!(needs("15").runs_on("26.1"));
        assert!(!needs("15.10").runs_on("15.9"));
    }

    #[test]
    fn a_rollout_reaches_everyone_in_its_hours() {
        let release = Release {
            release_date: Some("2026-01-01T00:00:00Z".into()),
            rollout_hours: Some(24.0),
            ..Release::default()
        };
        let released = 1_767_225_600_000.0;
        let reached = |release: &Release, hours: f64, bucket: f64| {
            let now = (released + hours * HOUR_MS) as u64;
            release.is_rolled_out(Channel::Stable, now, bucket)
        };
        assert!(reached(&release, 0.0, 0.049));
        assert!(!reached(&release, 8.0, 0.05));
        assert!(reached(&release, 16.0, 0.52));
        assert!(!reached(&release, 16.0, 0.53));
        assert!(reached(&release, 24.0, 0.999));
        // A clock that is a little behind waits, one that is far behind is wrong.
        assert!(!reached(&release, -1.0, 0.5));
        assert!(reached(&release, -3.0, 0.999));

        let now = released as u64;
        assert!(release.is_rolled_out(Channel::Nightly, now, 0.999));
        for (date, hours) in [
            (None, Some(24.0)),
            (Some("yesterday"), Some(24.0)),
            (Some("2026-01-01T00:00:00Z"), None),
            (Some("2026-01-01T00:00:00Z"), Some(0.0)),
        ] {
            let release = Release {
                release_date: date.map(str::to_string),
                rollout_hours: hours,
                ..Release::default()
            };
            assert!(reached(&release, 0.0, 0.999), "{date:?} {hours:?}");
        }
    }

    #[test]
    fn a_bucket_is_the_one_of_the_electron_shell() {
        // What its `rolloutBucket` answers.
        assert_eq!(bucket("a", "1"), 0.168_643_990_065_902_47);
        assert_ne!(bucket("a", "1"), bucket("a", "2"));
    }
}
