use std::collections::BTreeMap;

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
pub use sunrise_mod_package::manifest::JarRef;
use sunrise_release_sign::Channel;
use time::{
    Date, OffsetDateTime, format_description::well_known::Rfc3339, macros::format_description,
};
use url::Url;

macro_rules! text_type {
    ($name:ident, $expected:literal, $valid:expr) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        #[allow(dead_code)] // Only identifiers used for paths and lookups need view access.
        impl $name {
            pub fn parse(value: String) -> Result<Self, &'static str> {
                if ($valid)(&value) {
                    Ok(Self(value))
                } else {
                    Err($expected)
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Self::parse(String::deserialize(d)?).map_err(serde::de::Error::custom)
            }
        }
    };
}

text_type!(
    ProjectId,
    "expected an 8-character base62 project ID",
    |s: &str| {
        // Modrinth: apps/labrinth/src/database/models/ids.rs:29–30, 236.
        s.len() == 8 && s.bytes().all(|b| b.is_ascii_alphanumeric())
    }
);
text_type!(
    Slug,
    "expected a slug using a-z, 0-9, '-' or '_'",
    |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    }
);
text_type!(
    ModId,
    "expected an in-game ID valid in sunrise-mod.toml",
    sunrise_mod_package::manifest::valid_mod_id
);
text_type!(
    Sha256,
    "expected a 64-digit lowercase hexadecimal SHA-256",
    |s: &str| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
);
text_type!(
    RelativePath,
    "expected a relative path with forward slashes and no dot segments",
    |s: &str| {
        s.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.contains(['\\', ':'])
                && !part.chars().any(char::is_control)
        })
    }
);
text_type!(
    CalendarDate,
    "expected a calendar date in YYYY-MM-DD form",
    |s: &str| {
        Date::parse(
            s,
            format_description!("[year repr:full sign:automatic]-[month]-[day]"),
        )
        .is_ok_and(|date| date.to_string() == s && !s.starts_with('-'))
    }
);
text_type!(
    PublishedAt,
    "expected a UTC time in YYYY-MM-DDTHH:MM:SSZ form",
    |s: &str| OffsetDateTime::parse(s, &Rfc3339).is_ok_and(|time| PublishedAt::text(time) == s)
);

impl PublishedAt {
    fn text(time: OffsetDateTime) -> String {
        time.to_offset(time::UtcOffset::UTC)
            .format(format_description!(
                "[year repr:full]-[month]-[day]T[hour]:[minute]:[second]Z"
            ))
            .unwrap_or_default()
    }

    /// GitHub's publication time, to the second.
    pub fn of(time: OffsetDateTime) -> Result<Self, &'static str> {
        Self::parse(Self::text(time))
    }

    pub fn time(&self) -> OffsetDateTime {
        OffsetDateTime::parse(&self.0, &Rfc3339).expect("validated when parsed")
    }

    pub fn date(&self) -> &str {
        &self.0[..10]
    }
}
text_type!(
    RepositoryName,
    "expected a GitHub owner/repository name",
    github_repository
);

pub fn github_repository(s: &str) -> bool {
    s.split_once('/').is_some_and(|(owner, repo)| {
        github_login(owner)
            && !repo.is_empty()
            && repo != "."
            && repo != ".."
            && repo
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    })
}

fn github_login(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

text_type!(Login, "expected a GitHub login", github_login);
pub const RELEASE_WORKFLOW: &str = "sunrise-org/sunrise-mods/.github/workflows/release.yml";

text_type!(
    WorkflowUse,
    "expected the registry release workflow at a release-v<number> tag",
    |s: &str| {
        s.split_once('@')
            .is_some_and(|(path, tag)| path == RELEASE_WORKFLOW && workflow_tag(tag))
    }
);
text_type!(
    SignerWorkflowRef,
    "expected a signer workflow path at refs/tags/release-v<number>",
    |s: &str| {
        s.split_once('@').is_some_and(|(path, r)| {
            !path.is_empty() && r.strip_prefix("refs/tags/").is_some_and(workflow_tag)
        })
    }
);

fn workflow_tag(tag: &str) -> bool {
    tag.strip_prefix("release-v")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

text_type!(
    Commit,
    "expected a full lowercase game commit SHA",
    sunrise_mod_package::manifest::revision
);

text_type!(
    GameVersion,
    "expected a canonical Minecraft game version (e.g. 26.3, 26.4, 26.4.1)",
    sunrise_release_sign::is_game_version
);

pub fn is_stable_build(s: &str) -> bool {
    s.split_once('-').is_some_and(|(game, version)| {
        sunrise_release_sign::is_game_version(game)
            && Version::parse(version).is_ok_and(|v| v.pre.is_empty() && v.build.is_empty())
    })
}

pub fn build_game_line(s: &str) -> Option<&str> {
    for channel in [Channel::Nightly, Channel::Dev] {
        if let Some(parsed) = sunrise_release_sign::parse_build(channel, s)
            && CalendarDate::parse(parsed.date.to_owned()).is_ok()
        {
            return Some(parsed.game_line());
        }
    }
    if is_stable_build(s) {
        return s.split_once('-').map(|(game, _)| game);
    }
    None
}

pub fn is_valid_build_v3(s: &str) -> bool {
    build_game_line(s).is_some()
}

pub fn is_valid_build_v2(s: &str) -> bool {
    for channel in [Channel::Nightly, Channel::Dev] {
        if sunrise_release_sign::parse_build(channel, s)
            .is_some_and(|b| b.game.is_none() && CalendarDate::parse(b.date.to_owned()).is_ok())
        {
            return true;
        }
    }
    s.split_once('-').is_some_and(|(game, version)| {
        sunrise_release_sign::is_game_version(game)
            && game.split('.').all(|part| part.parse::<u64>().is_ok())
            && Version::parse(version).is_ok_and(|v| v.pre.is_empty() && v.build.is_empty())
    })
}

pub fn compare_game_version(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ap = a.split('.');
    let mut bp = b.split('.');
    for _ in 0..3 {
        let pa = ap.next().unwrap_or("0");
        let pb = bp.next().unwrap_or("0");
        let ord = (pa.len(), pa).cmp(&(pb.len(), pb));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

text_type!(
    BuildName,
    "expected a stable Sunrise tag or an exact Nightly/Dev build ID",
    is_valid_build_v3
);

impl BuildName {
    pub fn game_line(&self) -> GameVersion {
        let game = build_game_line(self.as_str()).expect("validated when parsed");
        GameVersion::parse(game.to_owned()).expect("validated when parsed")
    }

    pub fn is_v2(&self) -> bool {
        is_valid_build_v2(self.as_str())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseWorkflow {
    #[serde(rename = "uses")]
    pub uses: WorkflowUse,
}
text_type!(
    HttpsUrl,
    "expected an absolute HTTPS URL without credentials",
    |s: &str| { s.starts_with("https://") && web_url(s) }
);
text_type!(
    Link,
    "expected an absolute HTTP(S) URL without credentials",
    web_url
);
text_type!(Text, "expected nonblank text", |s: &str| !s
    .trim()
    .is_empty());

fn web_url(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://"))
        && !s.contains('\\')
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
        && Url::parse(s).is_ok_and(|url| {
            url.has_host() && url.username().is_empty() && url.password().is_none()
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(transparent)]
pub struct RepositoryId(std::num::NonZeroU64);

impl RepositoryId {
    pub fn file(self) -> String {
        format!("{}.toml", self.get())
    }

    pub fn get(self) -> u64 {
        self.0.get()
    }

    /// The ID a `registry/repositories/<id>.toml` file is named for, in its one decimal form.
    pub fn of_file(name: &str) -> Option<Self> {
        let id = name.strip_suffix(".toml")?.parse().ok().map(Self)?;
        (id.file() == name).then_some(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PackagePath {
    Root(RootPath),
    Folder(RelativePath),
}

impl PackagePath {
    pub fn parse(value: String) -> Result<Self, &'static str> {
        if value == "." {
            Ok(Self::Root(RootPath::Dot))
        } else {
            RelativePath::parse(value).map(Self::Folder)
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Root(_) => ".",
            Self::Folder(path) => path.as_str(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum RootPath {
    #[serde(rename = ".")]
    Dot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Mod,
    NativeMod,
    Modpack,
    Resourcepack,
    Shader,
    Shaderpack,
    Datapack,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub name: RepositoryName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<Vec<Package>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registrant: Vec<Registrant>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Registrant {
    pub id: std::num::NonZeroU64,
    pub login: Login,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub path: PackagePath,
    pub project: ProjectId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Categories {
    pub category: Vec<Category>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: Slug,
    pub icon: Slug,
    pub kinds: Vec<Kind>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub id: ProjectId,
    pub slug: Slug,
    #[serde(rename = "mod")]
    pub mod_id: ModId,
    pub kind: Kind,
    pub owners: Vec<Login>,
    pub repository: RepositoryId,
    pub path: PackagePath,
    pub workflow: Text,
    pub registered: CalendarDate,
    /// The watcher proposes no release of a paused project. Its registration, ID and publisher
    /// pin stay, and releases already in the registry stay listed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: Version,
    /// What the release's package is. Every release of a project has the project's `kind`.
    pub kind: Kind,
    pub tag: Text,
    pub published: PublishedAt,
    pub sunrise: BuildName,
    pub workflow: SignerWorkflowRef,
    /// The repository the release was signed from: the project's when the release was proposed.
    /// A later move of the project to another repository leaves it as it is.
    pub repository: RepositoryId,
    pub file: Asset,
    pub page: Asset,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    /// The original Java jars the package's manifest lists as `[[jar]]`, in manifest order. The
    /// registry stores only these references, never a jar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jars: Vec<JarRef>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub url: HttpsUrl,
    pub size: u64,
    pub sha256: Sha256,
    pub attestation: HttpsUrl,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    #[serde(rename = "mod")]
    pub mod_id: ModId,
    /// The manifest's requirement on the provider's version.
    pub version: VersionReq,
    pub project: Option<ProjectId>,
    pub required: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub name: Text,
    pub summary: Text,
    pub description: Text,
    pub authors: Vec<Text>,
    pub license: Text,
    pub homepage: Option<Link>,
    pub issues: Option<Link>,
    pub source: Option<Link>,
    pub icon: RelativePath,
    #[serde(default)]
    pub categories: Vec<Slug>,
    pub screenshots: Vec<Screenshot>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Screenshot {
    pub path: RelativePath,
    pub caption: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fit {
    #[serde(default)]
    pub release: Vec<FitRelease>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FitRelease {
    pub version: Version,
    /// The release's package the verdicts were judged from.
    pub package: Sha256,
    /// [`crate::fit::RULES`] when they were judged.
    pub rules: u32,
    /// Each build the release fits, with the digest of the surface it was judged against.
    #[serde(default)]
    pub fits: BTreeMap<BuildName, Sha256>,
    #[serde(default)]
    pub does_not_fit: BTreeMap<BuildName, Sha256>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revocations {
    #[serde(default)]
    pub revoked: Vec<Revocation>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Revocation {
    pub project: ProjectId,
    pub sha256: Option<Sha256>,
    pub reason: Text,
    pub date: CalendarDate,
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::*;

    #[test]
    fn game_version_accepts_canonical_only() {
        for ok in ["26.3", "26.4", "26.4.1", "26.0", "1.21.4", "0.1"] {
            assert!(GameVersion::parse(ok.into()).is_ok(), "{ok}");
        }
        for bad in ["026.3", "26.04", "26.4.01", "26.00", "26", "26.4.1.2", ""] {
            assert!(GameVersion::parse(bad.into()).is_err(), "{bad}");
        }
    }

    #[test]
    fn builds_distinguish_v2_and_v3_and_extract_game_line() {
        let legacy = [
            ("26.3-0.1.0", "26.3"),
            ("26.4.1-1.2.3", "26.4.1"),
            ("nightly-2026-12-20-0c02067", "26.3"),
            ("dev-2026-12-20-0c02067", "26.3"),
        ];
        for (id, game) in legacy {
            let parsed = BuildName::parse(id.into()).expect(id);
            assert!(parsed.is_v2(), "{id}");
            assert!(is_valid_build_v3(id), "{id}");
            assert_eq!(parsed.game_line().as_str(), game);
            assert_eq!(build_game_line(id), Some(game));
        }

        let v3_only = [
            ("nightly-26.3-2026-12-20-0c02067", "26.3"),
            ("nightly-26.4-2026-12-20-1a2b3c4", "26.4"),
            ("dev-26.4.1-2026-12-20-2b3c4d5", "26.4.1"),
            (
                "99999999999999999999999999.1-0.1.0",
                "99999999999999999999999999.1",
            ),
        ];
        for (id, game) in v3_only {
            let parsed = BuildName::parse(id.into()).expect(id);
            assert!(!parsed.is_v2(), "{id}");
            assert!(is_valid_build_v3(id), "{id}");
            assert_eq!(parsed.game_line().as_str(), game);
        }

        for bad in [
            "026.3-0.1.0",
            "26.04-0.1.0",
            "26.4.01-0.1.0",
            "26.4.1.2-0.1.0",
            "nightly-026.4-2026-12-20-1a2b3c4",
            "nightly-26.04-2026-12-20-1a2b3c4",
            "dev-26.4.01-2026-12-20-1a2b3c4",
            "nightly-26.4-2026-02-30-1a2b3c4",
            "nightly-2026-02-30-1a2b3c4",
            "26.4-0.1.0-rc.1",
            "26.4-0.1.0+meta",
        ] {
            assert!(!is_valid_build_v2(bad), "{bad}");
            assert!(!is_valid_build_v3(bad), "{bad}");
            assert_eq!(build_game_line(bad), None, "{bad}");
            assert!(BuildName::parse(bad.into()).is_err(), "{bad}");
        }
    }

    #[test]
    fn compare_game_version_handles_missing_patch_and_large_parts() {
        assert_eq!(compare_game_version("26.4", "26.4.0"), Ordering::Equal);
        assert_eq!(compare_game_version("26.4", "26.4.1"), Ordering::Less);
        assert_eq!(compare_game_version("26.10", "26.9"), Ordering::Greater);
        assert_eq!(
            compare_game_version(
                "99999999999999999999999999.0",
                "100000000000000000000000000.0"
            ),
            Ordering::Less
        );
    }
}
