//! Resolve an attested package's SDK commit to a published, signed Sunrise build.
use std::{collections::BTreeMap, fs};

use serde::Deserialize;
use sunrise_mod_package::{index, manifest::Native};
use sunrise_release_sign::{self as signing, Channel};

use crate::{
    github::{self, GitHub, Repo},
    schema::{
        BuildName, CalendarDate, RepositoryName, build_game_line, compare_game_version,
        is_stable_build,
    },
};

const INDEX: &str = "sdk.json";

pub struct Builds<'a> {
    github: &'a dyn GitHub,
    repository: RepositoryName,
    releases: Option<Vec<github::Release>>,
}

struct Candidate<'r> {
    build: String,
    game: String,
    target_commit: String,
    channel: Option<Channel>,
    is_versioned_nightly: bool,
    release: &'r github::Release,
}

impl<'a> Builds<'a> {
    pub fn new(github: &'a dyn GitHub) -> Result<Self, String> {
        Ok(Self {
            github,
            repository: RepositoryName::parse(signing::REPOSITORY.to_owned())?,
            releases: None,
        })
    }

    pub fn resolve(
        &mut self,
        pin: Option<&Native>,
        expected: Option<&BuildName>,
    ) -> Result<BuildName, String> {
        let repository = self.repository.clone();
        self.resolve_with(pin, expected, |release, build, expected_commit, channel| {
            let size = |name: &str| Ok(release.asset(name)?.size);
            signed_sdk(
                &release.tag_name,
                &size,
                &repository,
                build,
                expected_commit,
                release.target_commitish.as_deref(),
                channel,
            )
        })
    }

    fn resolve_with(
        &mut self,
        pin: Option<&Native>,
        expected: Option<&BuildName>,
        mut verify: impl FnMut(&github::Release, &str, &str, Option<Channel>) -> Result<Sdk, String>,
    ) -> Result<BuildName, String> {
        if self.releases.is_none() {
            self.releases = Some(self.github.releases(Repo::Named(&self.repository))?);
        }
        let releases = self
            .releases
            .as_deref()
            .ok_or("missing Sunrise release list")?;
        let valid_date = |d: &str| CalendarDate::parse(d.to_owned()).is_ok();
        let mut candidates = Vec::new();
        for release in releases.iter().filter(|r| r.published().is_some()) {
            let tag = &release.tag_name;
            let (build, game, short_commit, channel, is_rolling_nightly, is_versioned_nightly) =
                if let Some(nightly_tag) = signing::parse_nightly_tag(tag)
                    && nightly_tag.date.is_none_or(valid_date)
                {
                    let Some(version) = release
                        .name
                        .as_deref()
                        .and_then(|t| signing::build_title_version(Channel::Nightly, t))
                    else {
                        continue;
                    };
                    let Some(parsed) = signing::parse_build(Channel::Nightly, &version)
                        .filter(|p| valid_date(p.date))
                    else {
                        continue;
                    };
                    if parsed.game != nightly_tag.game
                        || !nightly_tag.date.is_none_or(|d| parsed.date == d)
                    {
                        continue;
                    }
                    let game = parsed.game_line().to_owned();
                    let short = parsed.commit.to_owned();
                    (
                        version,
                        game,
                        Some(short),
                        Some(Channel::Nightly),
                        nightly_tag.date.is_none(),
                        nightly_tag.game.is_some(),
                    )
                } else if let Some(dev_build) =
                    signing::parse_build(Channel::Dev, tag).filter(|b| valid_date(b.date))
                {
                    let Some(version) = release
                        .name
                        .as_deref()
                        .and_then(|t| signing::build_title_version(Channel::Dev, t))
                    else {
                        continue;
                    };
                    if version != *tag {
                        continue;
                    }
                    (
                        version,
                        dev_build.game_line().to_owned(),
                        Some(dev_build.commit.to_owned()),
                        Some(Channel::Dev),
                        false,
                        false,
                    )
                } else if is_stable_build(tag) {
                    let game = build_game_line(tag)
                        .expect("validated stable build")
                        .to_owned();
                    (tag.clone(), game, None, None, false, false)
                } else {
                    continue;
                };
            if pin.is_some_and(|n| {
                n.game != game
                    || short_commit
                        .as_deref()
                        .is_some_and(|s| !n.sunrise.starts_with(s))
            }) {
                continue;
            }
            if let Some(row) = expected {
                if row.as_str() != build {
                    continue;
                }
            } else if pin.is_none() && !is_rolling_nightly {
                continue;
            }
            let target_commit = self.github.tag_commit(Repo::Named(&self.repository), tag)?;
            if !sunrise_mod_package::manifest::revision(&target_commit) {
                return Err(format!("{tag}: GitHub returned an invalid tag commit"));
            }
            if let Some(native) = pin
                && target_commit != native.sunrise
            {
                continue;
            }
            if let Some(short) = short_commit.as_deref()
                && !target_commit.starts_with(short)
            {
                continue;
            }
            candidates.push(Candidate {
                build,
                game,
                target_commit,
                channel,
                is_versioned_nightly,
                release,
            });
        }
        if pin.is_none() && expected.is_none() {
            candidates.sort_by(|a, b| {
                compare_game_version(&b.game, &a.game)
                    .then_with(|| b.is_versioned_nightly.cmp(&a.is_versioned_nightly))
                    .then_with(|| b.build.cmp(&a.build))
            });
        } else {
            candidates.sort_by(|a, b| {
                a.channel
                    .is_some()
                    .cmp(&b.channel.is_some())
                    .then_with(|| b.build.cmp(&a.build))
            });
        }
        for candidate in candidates {
            check_release_target(
                &candidate.release.tag_name,
                &candidate.build,
                candidate.channel,
                &candidate.target_commit,
                candidate.release.target_commitish.as_deref(),
                false,
            )?;
            let sdk = verify(
                candidate.release,
                &candidate.build,
                &candidate.target_commit,
                candidate.channel,
            )?;
            if !sunrise_mod_package::manifest::revision(&sdk.build.commit) {
                return Err("signed SDK descriptor has no full commit".into());
            }
            if sdk.build.commit != candidate.target_commit {
                return Err(format!(
                    "{INDEX}: commit {} does not match target commit {}",
                    sdk.build.commit, candidate.target_commit
                ));
            }
            if candidate.channel.is_some()
                && !candidate
                    .build
                    .rsplit_once('-')
                    .is_some_and(|(_, short)| sdk.build.commit.starts_with(short))
            {
                return Err("signed SDK descriptor does not match the exact build name".into());
            }
            signing::check_game_version(
                &candidate.release.tag_name,
                &candidate.game,
                &sdk.build.game,
            )?;
            if pin.is_none_or(|n| n.sunrise == sdk.build.commit && n.game == sdk.build.game) {
                return Ok(BuildName::parse(candidate.build)?);
            }
        }
        Err(
            "no signed Sunrise release matches the package's SDK pin and the exact requested build"
                .into(),
        )
    }
}

#[derive(Debug, Deserialize)]
pub struct Sdk {
    schema: u32,
    pub build: SdkBuild,
}

#[derive(Debug, Deserialize)]
pub struct SdkBuild {
    pub commit: String,
    pub game: String,
}

#[derive(Deserialize)]
struct ReleaseFile {
    contract: u32,
    launcher_min: String,
    channel: String,
    build: String,
    commit: String,
    version_id: String,
    vanilla: String,
    protocol: u64,
    java_major: u32,
    rust: String,
    #[serde(default)]
    branch: Option<String>,
}

/// Verifies that a GitHub release's `target_commitish` agrees with its resolved Git tag commit.
pub fn check_release_target(
    tag: &str,
    build: &str,
    channel: Option<Channel>,
    tag_commit: &str,
    target_commitish: Option<&str>,
    has_release_file: bool,
) -> Result<(), String> {
    if !sunrise_mod_package::manifest::revision(tag_commit) {
        return Err(format!("release {tag}: invalid tag commit {tag_commit:?}"));
    }
    let Some(target) = target_commitish else {
        return Err(format!("release {tag}: missing target_commitish"));
    };
    let ok = if channel.is_some() {
        sunrise_mod_package::manifest::revision(target) && target == tag_commit
    } else {
        let expected_game = build_game_line(build)
            .ok_or_else(|| format!("release {tag}: invalid build ID {build:?}"))?;
        target == tag_commit
            || (expected_game == signing::LEGACY_GAME_LINE
                && !has_release_file
                && matches!(target, "release/26.3" | "main"))
    };
    if !ok {
        return Err(format!(
            "release {tag}: target_commitish {target:?} does not match tag commit {tag_commit}"
        ));
    }
    Ok(())
}

fn parse_unique_sums(sums: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let text = std::str::from_utf8(sums).map_err(|_| format!("{} is not text", signing::SUMS))?;
    let mut rows = BTreeMap::new();
    for (name, hex) in signing::parse_sums(text)? {
        if rows.insert(name.clone(), hex).is_some() {
            return Err(format!(
                "{}: duplicate checksum row for {name}",
                signing::SUMS
            ));
        }
    }
    Ok(rows)
}

fn is_release_token(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn validate_release_file(
    tag: &str,
    build: &str,
    expected_commit: &str,
    expected_game: &str,
    channel: Option<Channel>,
    sdk_commit: &str,
    release_bytes: &[u8],
) -> Result<(), String> {
    let rf = signing::RELEASE_FILE;
    let file: ReleaseFile =
        serde_json::from_slice(release_bytes).map_err(|e| format!("{rf}: {e}"))?;
    if file.contract != 1 {
        return Err(format!("{rf}: unsupported contract {}", file.contract));
    }
    semver::Version::parse(&file.launcher_min)
        .map_err(|e| format!("{rf}: invalid launcher_min {:?}: {e}", file.launcher_min))?;
    let expected_channel = match channel {
        Some(Channel::Nightly) => signing::NIGHTLY,
        Some(Channel::Dev) => signing::DEV,
        None => "stable",
    };
    if file.channel != expected_channel {
        return Err(format!("{rf}: channel mismatch: {}", file.channel));
    }
    if file.build != build {
        return Err(format!("{rf}: build mismatch: {}", file.build));
    }
    if file.commit != expected_commit || file.commit != sdk_commit {
        return Err(format!(
            "{rf}: commit {} != expected commit {expected_commit}",
            file.commit
        ));
    }
    if !signing::is_game_version(&file.version_id) {
        return Err(format!("{rf}: invalid version_id {:?}", file.version_id));
    }
    signing::check_game_version(tag, expected_game, &file.version_id)?;
    if !is_release_token(&file.vanilla) || !is_release_token(&file.rust) {
        return Err(format!("{rf}: invalid vanilla or rust version"));
    }
    if file.protocol == 0 || file.java_major == 0 {
        return Err(format!("{rf}: protocol and java_major must be positive"));
    }
    if let Some(branch) = file.branch.as_deref() {
        let valid = match channel {
            Some(Channel::Nightly) => {
                branch == "main" || branch == format!("nightly/{}", file.version_id)
            }
            Some(Channel::Dev) => branch == "main" || branch == format!("dev/{}", file.version_id),
            None => branch == format!("release/{}", file.version_id),
        };
        if !valid {
            return Err(format!("{rf}: invalid branch {branch:?}"));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn verify_signed_assets(
    tag: &str,
    build: &str,
    expected_commit: &str,
    target_commitish: Option<&str>,
    channel: Option<Channel>,
    sums: &[u8],
    sig: &str,
    keys: &[signing::PublicKey],
    mut read_asset: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Sdk, String> {
    let expected_game =
        build_game_line(build).ok_or_else(|| format!("build {build}: invalid build ID"))?;
    let tag_game =
        signing::tag_game_line(tag).ok_or_else(|| format!("{tag}: not a game release tag"))?;
    signing::check_game_version(tag, tag_game, expected_game)?;
    if !sunrise_mod_package::manifest::revision(expected_commit) {
        return Err(format!(
            "build {build}: invalid target commit {expected_commit:?}"
        ));
    }
    if let Some(ch) = channel {
        let parsed = signing::parse_build(ch, build)
            .ok_or_else(|| format!("build {build}: invalid {} build ID", ch.tag()))?;
        if !expected_commit.starts_with(parsed.commit) {
            return Err(format!(
                "build {build}: target commit {expected_commit} does not match build commit prefix {}",
                parsed.commit
            ));
        }
    }
    let sdk_digest = match channel {
        Some(ch) => signing::build_digest(ch, build, INDEX, Some(sums), Some(sig), keys)?,
        None => signing::signed_digest(build, INDEX, Some(sums), Some(sig), keys)?,
    };
    let sums_map = parse_unique_sums(sums)?;
    check_release_target(
        tag,
        build,
        channel,
        expected_commit,
        target_commitish,
        sums_map.contains_key(signing::RELEASE_FILE),
    )?;
    if sums_map.get(INDEX).map(String::as_str) != Some(sdk_digest.as_str()) {
        return Err(format!(
            "{}: inconsistent checksum row for {INDEX}",
            signing::SUMS
        ));
    }
    let sdk_bytes = read_asset(INDEX)?;
    signing::check(INDEX, &sdk_digest, &index::sha256(&sdk_bytes))?;
    let sdk: Sdk = serde_json::from_slice(&sdk_bytes).map_err(|e| format!("{INDEX}: {e}"))?;
    if sdk.schema != 1 {
        return Err("unsupported Sunrise SDK schema".into());
    }
    if !sunrise_mod_package::manifest::revision(&sdk.build.commit) {
        return Err("signed SDK descriptor has no full commit".into());
    }
    if sdk.build.commit != expected_commit {
        return Err(format!(
            "{INDEX}: commit {} does not match expected target commit {expected_commit}",
            sdk.build.commit
        ));
    }
    signing::check_game_version(tag, expected_game, &sdk.build.game)?;

    // Pre-contract 26.3 legacy releases may omit sunrise-release.json, while sdk.build.commit == expected_commit is always enforced.
    let rf = signing::RELEASE_FILE;
    let release_required = match channel {
        Some(ch) => signing::parse_build(ch, build).is_some_and(|b| b.game.is_some()),
        None => expected_game != signing::LEGACY_GAME_LINE,
    };
    match sums_map.get(rf) {
        Some(digest) => {
            let bytes = read_asset(rf)?;
            signing::check(rf, digest, &index::sha256(&bytes))?;
            validate_release_file(
                tag,
                build,
                expected_commit,
                expected_game,
                channel,
                &sdk.build.commit,
                &bytes,
            )?;
        }
        None if release_required => return Err(format!("build {build}: missing required {rf}")),
        None => {}
    }
    Ok(sdk)
}

/// Reads and authenticates `sdk.json` (and `sunrise-release.json` when present or required) for `build`.
pub fn signed_sdk(
    tag: &str,
    size: &dyn Fn(&str) -> Result<u64, String>,
    repository: &RepositoryName,
    build: &str,
    expected_commit: &str,
    target_commitish: Option<&str>,
    channel: Option<Channel>,
) -> Result<Sdk, String> {
    check_release_target(
        tag,
        build,
        channel,
        expected_commit,
        target_commitish,
        false,
    )?;
    const MAX_METADATA: u64 = 16 << 20;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let read = |name: &str| -> Result<Vec<u8>, String> {
        let size = size(name)?;
        let url = format!(
            "https://github.com/{}/releases/download/{}/{}",
            repository.as_str(),
            github::encode(tag),
            name
        );
        let dest = dir.path().join(name);
        github::download(&url, &dest, size.min(MAX_METADATA))?;
        let bytes = fs::read(dest).map_err(|e| e.to_string())?;
        if bytes.len() as u64 != size {
            return Err(format!("{name}: size does not match the Sunrise release"));
        }
        Ok(bytes)
    };
    let sums = read(signing::SUMS)?;
    let sig = read(if channel.is_some() {
        signing::SIGNATURE_V2
    } else {
        signing::SIGNATURE
    })?;
    let sig = std::str::from_utf8(&sig).map_err(|e| e.to_string())?;
    let keys = signing::trusted_keys();
    verify_signed_assets(
        tag,
        build,
        expected_commit,
        target_commitish,
        channel,
        &sums,
        sig,
        &keys,
        read,
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{registry::ProjectEntry, schema::ProjectId};

    const CONTRACT_TEST_PUB: &str = "Y+BMn/yBRxa189nrN89tOG/VIDZao6Fp2UFIsn+qNaQ=";
    const CONTRACT_TEST_PRIV: &str =
        "MC4CAQAwBQYDK2VwBCIEIFNVTlJJU0UtVEVTVC1PTkxZLUVEMjU1MTktU0VFRC0x";
    const C263: &str = "0c02067000000000000000000000000000000001";
    const F48_COMMIT: &str = "1a2b3c4000000000000000000000000000000002";
    const C2641: &str = "2b3c4d5000000000000000000000000000000003";
    const SAME_PREFIX: &str = "1a2b3c4000000000000000000000000000000099";
    const F48_BUILD: &str = "nightly-26.4-2026-12-20-1a2b3c4";
    const DEV264: &str = "dev-26.4-2026-12-20-1a2b3c4";
    const N264: &str = "nightly-26.4";
    const S264: &str = "26.4-0.1.0";
    const NT: &str = "Nightly 26.4 2026-12-20 · 1a2b3c4";
    const DT: &str = "Dev 26.4 2026-12-20 · 1a2b3c4";
    const F48_SUMS: &str = "1242d5b462a0bb39f4e36cba87ae065dd48f9ca8540fbe20413218f31907f579  sunrise-linux-x86_64.tar.gz\nc4fdb48ee1474848e0bfd9a25cea017ea818447ef3368d7e95d08cf3aa093e81  sunrise-release.json\ne41ee54c8836a07d43c13fa1c02ed0b5bf909d86ed4a920cf069fec1341a858a  sdk.json\n";
    const F48_V2_SIG: &str =
        "f2XZMVWUVmpcKi4cLeBP/8Y9Jw1tGX94kLVKWr0BWbjzb1NbmycDttvwRdPleyz7qlAAIGQeAEiYKUusxzj8AA==";

    fn contract_keys() -> Vec<signing::PublicKey> {
        signing::parse_keys(CONTRACT_TEST_PUB).unwrap()
    }

    fn contract_key() -> signing::SigningKey {
        signing::SigningKey::from_base64(CONTRACT_TEST_PRIV).unwrap()
    }

    fn rel_json(channel: &str, build: &str, commit: &str, mc: &str, branch: &str) -> String {
        format!(
            "{{\n  \"contract\": 1,\n  \"launcher_min\": \"1.0.0\",\n  \"channel\": \"{channel}\",\n  \"build\": \"{build}\",\n  \"commit\": \"{commit}\",\n  \"version_id\": \"{mc}\",\n  \"vanilla\": \"{mc}\",\n  \"protocol\": 778,\n  \"java_major\": 25,\n  \"rust\": \"1.99.1\",\n  \"branch\": \"{branch}\"\n}}\n"
        )
    }

    fn fixture_sdk_json_dated(commit: &str, mc: &str, date: &str) -> String {
        const TAIL: &str = "  \"package_format\": 6,\n  \"toolchain\": {\n    \"rust\": \"1.99.1\"\n  },\n  \"content_api\": \"0.2\",\n  \"surface\": {\n    \"hash\": \"abababababababababababababababab\"\n  },\n  \"mixins\": {\n    \"rev\": \"e59da9094f0c2fdda6c627fe9eff22dec6a906f0\",\n    \"patch\": \"0000000000000000000000000000000000000000000000000000000000000000\"\n  },\n  \"assets\": {},\n  \"inputs\": {\n    \"routes\": {\n      \"package\": {\n        \"program\": [\n          \"sunrise-ctl\",\n          \"sunrise-prepare\",\n          \"sunrise-server\",\n          \"sunrise-port-pack\"\n        ],\n        \"checkout\": [\n          \"exporters/manifest.json\"\n        ]\n      },\n      \"package-server\": {\n        \"program\": [\n          \"sunrise-prepare\",\n          \"sunrise-server\"\n        ],\n        \"checkout\": [\n          \"exporters/manifest.json\"\n        ]\n      },\n      \"api\": {\n        \"sdk\": [\n          \"runtime\",\n          \"api\"\n        ]\n      },\n      \"engine\": {\n        \"sdk\": [\n          \"runtime\",\n          \"api\",\n          \"engine\"\n        ]\n      },\n      \"tool\": {\n        \"sdk\": [\n          \"tool\"\n        ]\n      }\n    },\n    \"how\": {\n      \"sunrise-ctl\": \"cargo build PROFILE -p sunrise-client-lib --bin sunrise-ctl\",\n      \"sunrise-prepare\": \"cargo build PROFILE -p sunrise-prepare\",\n      \"sunrise-server\": \"cargo build PROFILE -p sunrise-server\",\n      \"sunrise-port-pack\": \"cargo build PROFILE -p sunrise-port-pack\",\n      \"exporters/manifest.json\": \"sunrise-prepare compile-exporters --root CHECKOUT, then copy its server, client and manifest.json into CHECKOUT/exporters/\",\n      \"runtime\": \"the SDK release of the game's exact commit\",\n      \"api\": \"the SDK release of the game's exact commit\",\n      \"engine\": \"the SDK release of the game's exact commit\",\n      \"tool\": \"the SDK release of the game's exact commit\"\n    },\n    \"members\": {\n      \"runtime\": [\n        \"sunrise-prebuilt.json\",\n        \"bin/@program:sunrise-client\",\n        \"deps/@dylib:sunrise_mod_host\",\n        \"deps/@dylib:mod_api\",\n        \"deps/@dylib:mod_vocab\"\n      ],\n      \"api\": [\n        \"native_mod_entry.rs.template\",\n        \"internals.json\",\n        \"loops.json\",\n        \"deps/@rmeta:mod_api\"\n      ]\n    }\n  }\n}\n";
        format!(
            "{{\n  \"schema\": 1,\n  \"build\": {{\n    \"commit\": \"{commit}\",\n    \"game\": \"{mc}\",\n    \"date\": \"{date}\"\n  }},\n{TAIL}"
        )
    }

    fn fixture_sdk(commit: &str, mc: &str) -> String {
        fixture_sdk_json_dated(commit, mc, "2026-12-20")
    }

    struct FakeGitHub {
        releases: Vec<(String, String, Option<String>)>,
        tags: BTreeMap<String, String>,
    }

    impl FakeGitHub {
        fn new(rows: &[(&str, &str, Option<&str>, Option<&str>)]) -> Self {
            let releases = rows
                .iter()
                .map(|&(t, n, tc, _)| (t.into(), n.into(), tc.map(str::to_owned)))
                .collect();
            let tags = rows
                .iter()
                .filter_map(|&(t, _, _, c)| c.map(|c| (t.into(), c.into())))
                .collect();
            Self { releases, tags }
        }

        fn synced(rows: &[(&str, &str, &str)]) -> Self {
            let expanded: Vec<_> = rows
                .iter()
                .map(|&(t, n, c)| (t, n, Some(c), Some(c)))
                .collect();
            Self::new(&expanded)
        }
    }

    impl GitHub for FakeGitHub {
        fn repository(&self, _: Repo<'_>) -> Result<github::Repository, String> {
            unreachable!()
        }
        fn releases(&self, _: Repo<'_>) -> Result<Vec<github::Release>, String> {
            let rows: Vec<_> = self
                .releases
                .iter()
                .map(|(t, n, tc)| json!({"tag_name": t, "target_commitish": tc, "name": n, "published_at": "2026-12-20T00:00:00Z", "draft": false, "assets": []}))
                .collect();
            serde_json::from_value(json!(rows)).map_err(|e| e.to_string())
        }
        fn release_branches(
            &self,
            _: &BTreeMap<ProjectId, ProjectEntry>,
        ) -> Result<github::ReleaseBranches, String> {
            unreachable!()
        }
        fn tag_commit(&self, _: Repo<'_>, tag: &str) -> Result<String, String> {
            self.tags
                .get(tag)
                .cloned()
                .ok_or_else(|| format!("missing tag {tag}"))
        }
    }

    fn fake_sdk(commit: &str, game: &str) -> Sdk {
        let build = SdkBuild {
            commit: commit.into(),
            game: game.into(),
        };
        Sdk { schema: 1, build }
    }

    fn resolve_one(
        gh: &FakeGitHub,
        pin: Option<&Native>,
        expected: Option<&str>,
        verify: impl FnMut(&github::Release, &str, &str, Option<Channel>) -> Result<Sdk, String>,
    ) -> Result<BuildName, String> {
        let exp = expected.map(|id| BuildName::parse(id.into()).unwrap());
        Builds::new(gh)
            .unwrap()
            .resolve_with(pin, exp.as_ref(), verify)
    }

    #[test]
    fn content_only_mod_resolves_versioned_rolling_nightly_without_singleton_nightly() {
        let gh = FakeGitHub::new(&[
            ("26.4-0.1.0", "26.4-0.1.0", None, None),
            ("nightly-26.4-2026-12-20", NT, None, None),
            ("nightly-26.4", NT, Some(F48_COMMIT), Some(F48_COMMIT)),
            (DEV264, DT, None, None),
        ]);
        let got = resolve_one(&gh, None, None, |r, b, c, ch| {
            assert_eq!(r.tag_name, "nightly-26.4");
            assert_eq!((b, c, ch), (F48_BUILD, F48_COMMIT, Some(Channel::Nightly)));
            Ok(fake_sdk(F48_COMMIT, "26.4"))
        });
        assert_eq!(got.unwrap().as_str(), F48_BUILD);
    }

    #[test]
    fn content_only_mod_orders_highest_game_version_then_versioned_over_legacy() {
        let r263 = [
            ("nightly", "Nightly 2026-12-20 · 0c02067", C263),
            ("nightly-26.3", "Nightly 26.3 2026-12-20 · 0c02067", C263),
        ];
        let gh_all = FakeGitHub::synced(&[
            r263[0],
            r263[1],
            ("nightly-26.4", NT, F48_COMMIT),
            (
                "nightly-26.4.1",
                "Nightly 26.4.1 2026-12-20 · 2b3c4d5",
                C2641,
            ),
        ]);
        let got = resolve_one(&gh_all, None, None, |_, build, _, _| {
            let g = build_game_line(build).unwrap();
            let c = match g {
                "26.4.1" => C2641,
                "26.4" => F48_COMMIT,
                _ => C263,
            };
            Ok(fake_sdk(c, g))
        });
        assert_eq!(got.unwrap().as_str(), "nightly-26.4.1-2026-12-20-2b3c4d5");
        let gh_263 = FakeGitHub::synced(&r263);
        let got_263 = resolve_one(&gh_263, None, None, |_, _, _, _| Ok(fake_sdk(C263, "26.3")));
        assert_eq!(got_263.unwrap().as_str(), "nightly-26.3-2026-12-20-0c02067");
    }

    #[test]
    fn native_mod_pin_matches_game_line_and_prefers_stable() {
        let pin: Native =
            serde_json::from_value(json!({"game": "26.4", "sunrise": F48_COMMIT})).unwrap();
        let gh = FakeGitHub::synced(&[
            ("nightly-26.4", NT, F48_COMMIT),
            ("26.4-0.1.0", "26.4-0.1.0", F48_COMMIT),
        ]);
        let got = resolve_one(&gh, Some(&pin), None, |_, _, _, _| {
            Ok(fake_sdk(F48_COMMIT, "26.4"))
        });
        assert_eq!(got.unwrap().as_str(), "26.4-0.1.0");
    }

    #[test]
    fn f48_distinct_commit_and_release_date_fixture_verifies_and_rejects_commit_date() {
        let keys = contract_keys();
        let rel = rel_json("nightly", F48_BUILD, F48_COMMIT, "26.4", "nightly/26.4");
        let sdk = fixture_sdk_json_dated(F48_COMMIT, "26.4", "2026-12-19");
        let assets = |n: &str| Ok((if n == INDEX { &sdk } else { &rel }).as_bytes().to_vec());
        let run = |tag, build| {
            verify_signed_assets(
                tag,
                build,
                F48_COMMIT,
                Some(F48_COMMIT),
                Some(Channel::Nightly),
                F48_SUMS.as_bytes(),
                F48_V2_SIG,
                &keys,
                &assets,
            )
        };
        for tag in ["nightly-26.4", "nightly-26.4-2026-12-20"] {
            let s = run(tag, F48_BUILD).unwrap();
            assert_eq!(
                (s.build.commit.as_str(), s.build.game.as_str()),
                (F48_COMMIT, "26.4")
            );
        }
        assert!(
            run("nightly-26.4-2026-12-19", "nightly-26.4-2026-12-19-1a2b3c4")
                .unwrap_err()
                .contains("signature")
        );
    }

    fn verify_target(
        tag: &str,
        build: &str,
        commit: &str,
        target: Option<&str>,
        sdk: &str,
        rel: Option<&str>,
    ) -> Result<Sdk, String> {
        let mut files = vec![(INDEX.to_owned(), signing::sha256_hex(sdk.as_bytes()))];
        if let Some(rel) = rel {
            files.push((
                signing::RELEASE_FILE.to_owned(),
                signing::sha256_hex(rel.as_bytes()),
            ));
        }
        let sums = signing::sums_file(&files);
        let sig = contract_key().sign(build, sums.as_bytes());
        verify_signed_assets(
            tag,
            build,
            commit,
            target,
            Channel::of(build),
            sums.as_bytes(),
            &sig,
            &contract_keys(),
            |name| match name {
                INDEX => Ok(sdk.as_bytes().to_vec()),
                n if n == signing::RELEASE_FILE => Ok(rel.unwrap().as_bytes().to_vec()),
                other => Err(format!("unexpected asset {other}")),
            },
        )
    }

    fn verify_pair(
        tag: &str,
        build: &str,
        commit: &str,
        sdk: &str,
        rel: Option<&str>,
    ) -> Result<Sdk, String> {
        verify_target(tag, build, commit, Some(commit), sdk, rel)
    }

    #[test]
    fn signed_assets_enforce_required_release_file_and_game_bindings() {
        let (sdk_264, sdk_263_wrong, sdk_263) = (
            fixture_sdk(F48_COMMIT, "26.4"),
            fixture_sdk(F48_COMMIT, "26.3"),
            fixture_sdk(C263, "26.3"),
        );
        let rel_ok = rel_json("nightly", F48_BUILD, F48_COMMIT, "26.4", "nightly/26.4");
        let rel_wrong = rel_json("nightly", F48_BUILD, F48_COMMIT, "26.3", "nightly/26.4");
        for (tag, build) in [(N264, F48_BUILD), (S264, S264)] {
            let err = verify_pair(tag, build, F48_COMMIT, &sdk_264, None).unwrap_err();
            assert!(err.contains(signing::RELEASE_FILE), "{err}");
        }
        let b263 = "nightly-2026-12-20-0c02067";
        assert_eq!(
            verify_pair("nightly", b263, C263, &sdk_263, None)
                .unwrap()
                .build
                .game,
            "26.3"
        );
        for (sdk, rel) in [(&sdk_264, &rel_wrong), (&sdk_263_wrong, &rel_ok)] {
            let err = verify_pair(N264, F48_BUILD, F48_COMMIT, sdk, Some(rel)).unwrap_err();
            assert!(err.contains("26.3") && err.contains("26.4"), "{err}");
        }
    }

    #[test]
    fn f94_target_commit_mismatch_rejected_even_with_matching_prefix() {
        for (tag, title, id) in [
            (N264, NT, F48_BUILD),
            (DEV264, DT, DEV264),
            (S264, S264, S264),
        ] {
            let gh = FakeGitHub::synced(&[(tag, title, SAME_PREFIX)]);
            let err = resolve_one(&gh, None, Some(id), |_, _, commit, _| {
                assert_eq!(commit, SAME_PREFIX);
                Ok(fake_sdk(F48_COMMIT, "26.4"))
            })
            .unwrap_err();
            assert!(err.contains("target commit"), "{tag}: {err}");
        }
        let moved = FakeGitHub::synced(&[(N264, NT, C263)]);
        assert!(resolve_one(&moved, None, None, |_, _, _, _| unreachable!()).is_err());

        let sdk = fixture_sdk(F48_COMMIT, "26.4");
        let rel_ok = rel_json("nightly", F48_BUILD, F48_COMMIT, "26.4", "nightly/26.4");
        let rel_other = rel_json("nightly", F48_BUILD, SAME_PREFIX, "26.4", "nightly/26.4");
        let rel_stable = rel_json("stable", S264, F48_COMMIT, "26.4", "release/26.4");
        for (tag, build, rel) in [(N264, F48_BUILD, &rel_ok), (S264, S264, &rel_stable)] {
            let err = verify_pair(tag, build, SAME_PREFIX, &sdk, Some(rel)).unwrap_err();
            assert!(err.contains("expected target commit"), "{tag}: {err}");
        }
        let err = verify_pair(N264, F48_BUILD, F48_COMMIT, &sdk, Some(&rel_other)).unwrap_err();
        assert!(err.contains("expected commit"), "{err}");
    }

    #[test]
    fn f94_release_target_commitish_binding_and_historic_26_3_compat() {
        let (n_tag, s264, s263) = ("nightly-26.4", "26.4-0.1.0", "26.3-0.1.0");
        let (sdk_264, sdk_263) = (fixture_sdk(F48_COMMIT, "26.4"), fixture_sdk(C263, "26.3"));
        let rel_n = rel_json("nightly", F48_BUILD, F48_COMMIT, "26.4", "nightly/26.4");
        let rel_d = rel_json("dev", DEV264, F48_COMMIT, "26.4", "dev/26.4");
        let rel_s264 = rel_json("stable", s264, F48_COMMIT, "26.4", "release/26.4");
        let rel_s263 = rel_json("stable", s263, C263, "26.3", "release/26.3");
        let bad_resolve = |tag, title, id, commit, bad: &[Option<&str>]| {
            let g = build_game_line(id).unwrap();
            for &t in bad {
                let gh = FakeGitHub::new(&[(tag, title, t, Some(commit))]);
                let err = resolve_one(&gh, None, Some(id), |_, _, _, _| Ok(fake_sdk(commit, g)))
                    .unwrap_err();
                assert!(err.contains("target_commitish"), "{tag} {t:?}: {err}");
            }
        };
        let bad_with = |b| [Some(SAME_PREFIX), Some(b), Some("main"), None];
        let (bad_n, bad_d) = (bad_with("nightly/26.4"), bad_with("dev/26.4"));
        let (bad_s264, bad_s263_rf) = (bad_with("release/26.4"), bad_with("release/26.3"));
        let bad_s263 = [Some(SAME_PREFIX), Some("release/26.4"), None];
        bad_resolve(n_tag, NT, F48_BUILD, F48_COMMIT, &bad_n);
        bad_resolve(DEV264, DT, DEV264, F48_COMMIT, &bad_d);
        bad_resolve(s264, s264, s264, F48_COMMIT, &bad_s264);
        bad_resolve(s263, s263, s263, C263, &bad_s263);

        let check_assets = |tag, build, rel: Option<&str>, bad: &[Option<&str>]| {
            let (c, sdk) = if build_game_line(build) == Some("26.3") {
                (C263, &sdk_263)
            } else {
                (F48_COMMIT, &sdk_264)
            };
            verify_pair(tag, build, c, sdk, rel).unwrap();
            for &t in bad {
                let err = verify_target(tag, build, c, t, sdk, rel).unwrap_err();
                assert!(err.contains("target_commitish"), "{tag} {t:?}: {err}");
            }
        };
        check_assets(n_tag, F48_BUILD, Some(&rel_n), &bad_n);
        check_assets(DEV264, DEV264, Some(&rel_d), &bad_d);
        check_assets(s264, s264, Some(&rel_s264), &bad_s264);
        check_assets(s263, s263, Some(&rel_s263), &bad_s263_rf);
        let bad_leg = [Some(SAME_PREFIX), Some("main"), None];
        check_assets("nightly", "nightly-2026-12-20-0c02067", None, &bad_leg);
        check_assets(s263, s263, None, &bad_s263);
        for target in ["release/26.3", "main"] {
            let gh = FakeGitHub::new(&[(s263, s263, Some(target), Some(C263))]);
            let ok = |_: &github::Release, _: &str, _: &str, _: Option<Channel>| {
                Ok(fake_sdk(C263, "26.3"))
            };
            assert_eq!(
                resolve_one(&gh, None, Some(s263), ok).unwrap().as_str(),
                s263
            );
            verify_target(s263, s263, C263, Some(target), &sdk_263, None).unwrap();
        }
    }

    #[test]
    fn f95_duplicate_checksum_rows_are_rejected() {
        let (key, keys) = (contract_key(), contract_keys());
        let sdk = fixture_sdk(F48_COMMIT, "26.4");
        let rel = rel_json("nightly", F48_BUILD, F48_COMMIT, "26.4", "nightly/26.4");
        let sh = signing::sha256_hex(sdk.as_bytes());
        let rh = signing::sha256_hex(rel.as_bytes());
        let (oh, rf) = ("a".repeat(64), signing::RELEASE_FILE);
        let assets = |n: &str| Ok((if n == INDEX { &sdk } else { &rel }).as_bytes().to_vec());
        for (sums, needle) in [
            (format!("{sh}  {INDEX}\n{sh}  {INDEX}\n{rh}  {rf}\n"), INDEX),
            (format!("{sh}  {INDEX}\n{oh} *{INDEX}\n{rh}  {rf}\n"), INDEX),
            (format!("{sh}  {INDEX}\n{rh}  {rf}\n{rh}  {rf}\n"), rf),
            (format!("{sh}  {INDEX}\n{rh}  {rf}\n{oh}  {rf}\n"), rf),
        ] {
            let (sig, c) = (key.sign(F48_BUILD, sums.as_bytes()), F48_COMMIT);
            let ch = Some(Channel::Nightly);
            let err = verify_signed_assets(
                "nightly-26.4",
                F48_BUILD,
                c,
                Some(c),
                ch,
                sums.as_bytes(),
                &sig,
                &keys,
                &assets,
            )
            .unwrap_err();
            assert!(err.contains("duplicate") && err.contains(needle), "{err}");
        }
    }

    #[test]
    fn f95_contract_1_fields_branch_binding_and_unknown_fields() {
        let sdk = fixture_sdk(F48_COMMIT, "26.4");
        let check = |tag, build, doc: serde_json::Value| {
            verify_pair(tag, build, F48_COMMIT, &sdk, Some(&doc.to_string()))
        };
        let base = |ch: &str, build: &str, branch: Option<&str>| {
            let mut obj = json!({"contract": 1, "launcher_min": "1.0.0", "channel": ch, "build": build, "commit": F48_COMMIT, "version_id": "26.4", "vanilla": "26.4", "protocol": 778, "java_major": 25, "rust": "1.99.1"});
            if let Some(b) = branch {
                obj["branch"] = json!(b);
            }
            obj
        };
        let (n_tag, s264) = ("nightly-26.4", "26.4-0.1.0");
        for field in ["launcher_min", "vanilla", "protocol", "java_major", "rust"] {
            let mut doc = base("nightly", F48_BUILD, Some("nightly/26.4"));
            doc.as_object_mut().unwrap().remove(field);
            assert!(check(n_tag, F48_BUILD, doc).is_err());
        }
        for (field, bad) in [
            ("launcher_min", json!("not-semver")),
            ("vanilla", json!("")),
            ("vanilla", json!("26.4 beta")),
            ("protocol", json!(0)),
            ("java_major", json!(0)),
            ("rust", json!("")),
            ("rust", json!("1.99.1\n")),
        ] {
            let mut doc = base("nightly", F48_BUILD, Some("nightly/26.4"));
            doc[field] = bad;
            assert!(check(n_tag, F48_BUILD, doc).is_err());
        }
        let check_branches = |tag, build, name, ok: &[Option<&str>], bad: &[&str]| {
            for &b in ok {
                check(tag, build, base(name, build, b)).unwrap();
            }
            for &b in bad {
                assert!(check(tag, build, base(name, build, Some(b))).is_err());
            }
        };
        let n_ok = [None, Some("main"), Some("nightly/26.4")];
        let n_bad = ["", "dev/26.4", "nightly/26.3", "release/26.4"];
        let d_ok = [None, Some("main"), Some("dev/26.4")];
        let d_bad = ["", "nightly/26.4", "dev/26.3", "release/26.4"];
        let s_ok = [None, Some("release/26.4")];
        let s_bad = ["", "main", "release/26.3", "nightly/26.4"];
        check_branches(n_tag, F48_BUILD, "nightly", &n_ok, &n_bad);
        check_branches(DEV264, DEV264, "dev", &d_ok, &d_bad);
        check_branches(s264, s264, "stable", &s_ok, &s_bad);
        let mut extra = base("nightly", F48_BUILD, Some("nightly/26.4"));
        extra["future_extension"] = json!({"nested": [1, 2]});
        check(n_tag, F48_BUILD, extra).unwrap();
    }
}
