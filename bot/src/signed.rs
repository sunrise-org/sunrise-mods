use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use semver::{Version, VersionReq};
use serde::Deserialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    builds::{self, Build},
    index_signature,
    schema::{
        BuildName, CalendarDate, Commit, GameVersion, HttpsUrl, JarRef, Kind, Link, ModId,
        PackagePath, ProjectId, RepositoryId, RepositoryName, Sha256, Slug, Text,
    },
};

// Existing Sunrise mod tool's sdk_fetch::SMALL.
pub const SMALL: u64 = 16 << 20;
pub const SCHEMA_V2: u8 = 2;
pub const SCHEMA_V3: u8 = 3;
const MAX_PROJECT_CATEGORIES: usize = 8;

#[allow(dead_code)]
pub struct Catalog {
    pub schema: u8,
    pub builds: Vec<Build>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireCatalog {
    schema: u8,
    serial: u64,
    generated: String,
    #[serde(default)]
    builds: Vec<WireBuild>,
    categories: Vec<WireCategory>,
    projects: Vec<WireProject>,
    #[serde(default)]
    collections: Vec<WireCollection>,
    revoked: Vec<WireRevoked>,
}

#[derive(Deserialize)]
struct WireBuild {
    id: BuildName,
    commit: Commit,
    #[serde(default, deserialize_with = "deserialize_present_game")]
    game: Option<Option<GameVersion>>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireCategory {
    id: Slug,
    icon: Slug,
    kinds: Vec<Kind>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireProject {
    id: ProjectId,
    slug: Slug,
    #[serde(rename = "mod")]
    mod_id: ModId,
    kind: Kind,
    name: Text,
    summary: Text,
    description: Text,
    authors: Vec<String>,
    owners: Vec<String>,
    license: Text,
    #[serde(default)]
    homepage: Option<Link>,
    #[serde(default)]
    issues: Option<Link>,
    #[serde(default)]
    source: Option<Link>,
    icon: String,
    screenshots: Vec<WireScreenshot>,
    #[serde(default)]
    categories: Vec<Slug>,
    repository: WireRepository,
    workflow: String,
    releases: Vec<WireRelease>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireScreenshot {
    path: String,
    #[serde(default)]
    caption: String,
}

#[derive(Deserialize)]
struct WireRepository {
    id: RepositoryId,
    name: RepositoryName,
    path: PackagePath,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireRelease {
    version: String,
    published: CalendarDate,
    sunrise: BuildName,
    workflow: String,
    #[serde(default)]
    repository: Option<u64>,
    fits: Vec<BuildName>,
    #[serde(default)]
    does_not_fit: Vec<BuildName>,
    #[serde(default)]
    dependency_unavailable: Vec<WireDependencyUnavailable>,
    #[serde(default, deserialize_with = "unavailable_jars")]
    jar_unavailable: Vec<JarRef>,
    file: WireFile,
    #[serde(default)]
    dependencies: Vec<WireDependency>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireDependencyUnavailable {
    build: BuildName,
    #[serde(rename = "mod")]
    mod_id: ModId,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireFile {
    url: HttpsUrl,
    size: u64,
    sha256: Sha256,
    attestation: HttpsUrl,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireDependency {
    #[serde(rename = "mod")]
    mod_id: ModId,
    version: VersionReq,
    #[serde(default)]
    project: Option<ProjectId>,
    required: bool,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireCollection {
    id: ProjectId,
    name: Text,
    summary: Text,
    #[serde(default)]
    description: String,
    publisher: String,
    icon: String,
    members: Vec<WireCollectionMember>,
}

#[derive(Deserialize)]
struct WireCollectionMember {
    project: String,
    default: bool,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct WireRevoked {
    project: ProjectId,
    #[serde(default)]
    sha256: Option<Sha256>,
    reason: Text,
    date: CalendarDate,
}

fn deserialize_present_game<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<GameVersion>>, D::Error> {
    Option::<GameVersion>::deserialize(deserializer).map(Some)
}

fn unavailable_jars<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<JarRef>, D::Error> {
    #[derive(Deserialize)]
    struct Unavailable {
        id: String,
        version: String,
        sha512: String,
    }
    Vec::<Unavailable>::deserialize(d)?
        .into_iter()
        .map(|j| JarRef::new(j.id, j.version, j.sha512).map_err(serde::de::Error::custom))
        .collect()
}

#[allow(dead_code)]
pub fn verify(path: &Path, sig: &Path, key: &Path) -> Result<Catalog, String> {
    verify_for_schema(path, sig, key, SCHEMA_V2)
}

#[allow(dead_code)]
pub fn verify_v3(path: &Path, sig: &Path, key: &Path) -> Result<Catalog, String> {
    verify_for_schema(path, sig, key, SCHEMA_V3)
}

pub fn verify_for_schema(
    path: &Path,
    sig: &Path,
    key: &Path,
    expected_schema: u8,
) -> Result<Catalog, String> {
    if expected_schema != SCHEMA_V2 && expected_schema != SCHEMA_V3 {
        return Err(format!("unsupported registry schema {expected_schema}"));
    }
    let bytes = index_signature::verified_bytes_with_comment(path, sig, key, |comment| {
        (expected_schema == SCHEMA_V3) == (comment == index_signature::TRUSTED_COMMENT_V3)
    })?;
    parse_and_validate_catalog(&bytes, expected_schema)
}

fn parse_and_validate_catalog(bytes: &[u8], expected_schema: u8) -> Result<Catalog, String> {
    if expected_schema != SCHEMA_V2 && expected_schema != SCHEMA_V3 {
        return Err(format!("unsupported registry schema {expected_schema}"));
    }
    if bytes.len() as u64 > index_signature::MAX_INDEX {
        return Err(format!(
            "index exceeds {} bytes",
            index_signature::MAX_INDEX
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| format!("verified index UTF-8: {e}"))?;
    let index: WireCatalog =
        serde_json::from_str(text).map_err(|e| format!("verified index: {e}"))?;
    if index.schema != expected_schema {
        return Err(format!("verified index is not schema {expected_schema}"));
    }
    if !matches!(index.generated.as_bytes().get(10), Some(b'T' | b't'))
        || OffsetDateTime::parse(&index.generated, &Rfc3339).is_err()
    {
        return Err(format!("generated: invalid RFC 3339 {:?}", index.generated));
    }
    let v2 = expected_schema == SCHEMA_V2;
    check_builds(&index.builds, v2)?;
    let mut categories = HashMap::new();
    for cat in &index.categories {
        if categories.insert(cat.id.as_str(), cat).is_some() {
            return Err(format!("duplicate category id {:?}", cat.id.as_str()));
        }
    }
    let projects_by_id = check_projects(&index.projects, &categories, v2)?;
    check_collections(&index.collections, &projects_by_id)?;
    let mut seen_revoked = HashSet::new();
    for row in &index.revoked {
        let key = (
            row.project.as_str(),
            row.sha256.as_ref().map(Sha256::as_str),
        );
        if !seen_revoked.insert(key) {
            return Err(format!("revoked {}: duplicate takedown row", key.0));
        }
    }
    let builds = index
        .builds
        .into_iter()
        .map(|b| Build {
            id: b.id,
            commit: b.commit,
            game: b.game.flatten(),
        })
        .collect();
    Ok(Catalog {
        schema: index.schema,
        builds,
    })
}

fn check_builds(builds: &[WireBuild], v2: bool) -> Result<(), String> {
    builds::validate(builds.iter().map(|b| (&b.id, &b.commit)))?;
    for b in builds {
        let id = b.id.as_str();
        if v2 {
            check_v2_build(&b.id)?;
            if b.game.is_some() {
                return Err(format!("build {id} must not include game in schema 2"));
            }
        } else {
            let Some(Some(game)) = &b.game else {
                return Err(format!("build {id} missing required game line in schema 3"));
            };
            let (got, exp) = (game.as_str(), b.id.game_line());
            if got != exp.as_str() {
                return Err(format!(
                    "build {id} declares game {got}, expected {}",
                    exp.as_str()
                ));
            }
        }
    }
    Ok(())
}

fn check_projects<'a>(
    projects: &'a [WireProject],
    categories: &HashMap<&str, &WireCategory>,
    v2: bool,
) -> Result<HashMap<&'a str, &'a WireProject>, String> {
    let (mut by_id, mut slugs, mut repos) = (HashMap::new(), HashSet::new(), HashSet::new());
    for p in projects {
        let id = p.id.as_str();
        if by_id.insert(id, p).is_some() {
            return Err(format!("duplicate project id {id:?}"));
        }
        if !slugs.insert(p.slug.as_str()) {
            return Err(format!("duplicate project slug {:?}", p.slug.as_str()));
        }
        for (f, url) in [
            ("homepage", &p.homepage),
            ("issues", &p.issues),
            ("source", &p.source),
        ] {
            if let Some(u) = url {
                check_url_authority(u.as_str()).map_err(|e| format!("{id}: {f}: {e}"))?;
            }
        }
        check_page_path(id, &p.icon).map_err(|e| format!("{id}: icon: {e}"))?;
        if p.screenshots.is_empty() {
            return Err(format!("{id}: project must have at least one screenshot"));
        }
        for shot in &p.screenshots {
            check_page_path(id, &shot.path).map_err(|e| format!("{id}: screenshot: {e}"))?;
        }
        if p.categories.len() > MAX_PROJECT_CATEGORIES {
            return Err(format!("{id}: at most {MAX_PROJECT_CATEGORIES} categories"));
        }
        let mut seen_cats = HashSet::new();
        for cat in &p.categories {
            let c = cat.as_str();
            if !seen_cats.insert(c) {
                return Err(format!("{id}: duplicate category {c:?}"));
            }
            let Some(declared) = categories.get(c) else {
                return Err(format!("{id}: undeclared category {c:?}"));
            };
            if !declared.kinds.contains(&p.kind) {
                return Err(format!("{id}: category {c:?} wrong kind {:?}", p.kind));
            }
        }
        if !repos.insert((p.repository.id.get(), p.repository.path.as_str())) {
            return Err(format!("{id}: duplicate repository"));
        }
        if !valid_token(&p.workflow) || p.workflow.contains('@') {
            return Err(format!("{id}: invalid workflow {:?}", p.workflow));
        }
        if p.releases.is_empty() {
            return Err(format!("{id}: project must have at least one release"));
        }
        let mut versions = HashSet::new();
        for r in &p.releases {
            check_release(id, &p.workflow, r, v2)?;
            if !versions.insert(r.version.as_str()) {
                return Err(format!("{id}: duplicate release version {:?}", r.version));
            }
        }
    }
    Ok(by_id)
}

fn check_release(id: &str, wf: &str, r: &WireRelease, v2: bool) -> Result<(), String> {
    let at = |msg: String| format!("{id} {}: {msg}", r.version);
    Version::parse(&r.version).map_err(|e| at(format!("invalid version: {e}")))?;
    if v2 {
        check_v2_build(&r.sunrise)?;
    }
    check_release_workflow(wf, &r.workflow).map_err(|e| at(format!("workflow: {e}")))?;
    if r.repository == Some(0) {
        return Err(at("repository must be positive".into()));
    }
    let mut seen = HashSet::new();
    for b in &r.fits {
        if v2 {
            check_v2_build(b)?;
        }
        if !seen.insert(b.as_str()) {
            return Err(at(format!("duplicate fits entry {:?}", b.as_str())));
        }
    }
    for b in &r.does_not_fit {
        if v2 {
            check_v2_build(b)?;
        }
        if !seen.insert(b.as_str()) {
            return Err(at(format!(
                "duplicate or conflicting fit entry {:?}",
                b.as_str()
            )));
        }
    }
    for e in &r.dependency_unavailable {
        if v2 {
            check_v2_build(&e.build)?;
        }
    }
    check_url_authority(r.file.url.as_str()).map_err(|e| at(format!("file.url: {e}")))?;
    if r.file.size == 0 {
        return Err(at("file.size must be positive".into()));
    }
    check_url_authority(r.file.attestation.as_str())
        .map_err(|e| at(format!("file.attestation: {e}")))?;
    Ok(())
}

fn check_collections(
    collections: &[WireCollection],
    projects_by_id: &HashMap<&str, &WireProject>,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    for col in collections {
        let id = col.id.as_str();
        if projects_by_id.contains_key(id) || !seen.insert(id) {
            return Err(format!("invalid or duplicate collection id {id:?}"));
        }
        check_page_path(id, &col.icon).map_err(|e| format!("collection {id}: icon: {e}"))?;
        if col.members.len() < 2 || !col.members.iter().any(|m| m.default) {
            return Err(format!(
                "collection {id}: needs at least two members and one default"
            ));
        }
        let mut members = HashSet::new();
        for m in &col.members {
            let pid = m.project.as_str();
            let Some(p) = projects_by_id.get(pid) else {
                return Err(format!("collection {id}: member {pid:?} is not listed"));
            };
            if !members.insert(pid) {
                return Err(format!("collection {id}: member {pid:?} is duplicated"));
            }
            let owner = p.repository.name.as_str().split_once('/').map(|(o, _)| o);
            if owner != Some(col.publisher.as_str()) {
                return Err(format!("collection {id}: member {pid} publisher mismatch"));
            }
        }
    }
    Ok(())
}

fn check_v2_build(b: &BuildName) -> Result<(), String> {
    if !b.is_v2() {
        return Err(format!("build {} is not valid in schema 2", b.as_str()));
    }
    Ok(())
}

fn check_release_workflow(project_wf: &str, release_wf: &str) -> Result<(), String> {
    let Some((path, reference)) = release_wf.split_once('@') else {
        return Err(format!(
            "expected {project_wf:?}@refs/tags/release-v<number>"
        ));
    };
    if path != project_wf {
        return Err(format!(
            "workflow path {path:?} does not match project workflow"
        ));
    }
    let Some(num) = reference.strip_prefix("refs/tags/release-v") else {
        return Err(format!(
            "expected refs/tags/release-v<number>, got {reference:?}"
        ));
    };
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "expected numeric release-v<number> tag, got {reference:?}"
        ));
    }
    Ok(())
}

fn valid_token(s: &str) -> bool {
    !s.is_empty()
        && !s
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
}

fn check_url_authority(url: &str) -> Result<(), String> {
    let auth = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    if auth.is_empty() || auth.contains('@') || auth.ends_with(':') {
        return Err(format!("invalid URL authority in {url:?}"));
    }
    Ok(())
}

fn check_page_path(owner: &str, path: &str) -> Result<(), String> {
    let prefix = format!("pages/{owner}/");
    if !path.starts_with(&prefix) || !is_safe_relative_url_path(path) {
        return Err(format!(
            "expected relative path under {prefix:?}, got {path:?}"
        ));
    }
    Ok(())
}

fn is_safe_relative_url_path(path: &str) -> bool {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains(['\\', '?', '#'])
        || path.contains("://")
        || path
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace());
    !bad && path.split('/').all(|seg| {
        let lower = seg.to_ascii_lowercase();
        !seg.is_empty()
            && seg != "."
            && seg != ".."
            && !lower.contains("%2f")
            && !lower.contains("%5c")
            && !matches!(lower.as_str(), "%2e" | "%2e%2e" | ".%2e" | "%2e.")
    })
}

#[cfg(test)]
mod tests;
