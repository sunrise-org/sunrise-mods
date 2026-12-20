use serde_json::{Value, json};

use super::*;
use crate::schema::build_game_line;

struct Recorded {
    list: Value,
    tags: BTreeMap<String, Commit>,
    signed_commit: BTreeMap<String, String>,
    signed_game: BTreeMap<String, String>,
}

impl Releases for Recorded {
    fn releases(&self) -> Result<Vec<GithubRelease>, String> {
        serde_json::from_value(self.list.clone()).map_err(|e| e.to_string())
    }

    fn tag_commits(&self) -> Result<BTreeMap<String, Commit>, String> {
        Ok(self.tags.clone())
    }

    fn signed_info(
        &self,
        release: &GithubRelease,
        build: &str,
        expected_commit: &Commit,
        channel: Option<Channel>,
    ) -> Result<SignedSdkInfo, String> {
        let tag_commit = self
            .tags
            .get(&release.tag_name)
            .ok_or_else(|| format!("missing tag {}", release.tag_name))?;
        assert_eq!(expected_commit, tag_commit);
        game_build::check_release_target(
            &release.tag_name,
            build,
            channel,
            expected_commit.as_str(),
            Some(release.target_commitish.as_str()),
            false,
        )?;
        let commit = self
            .signed_commit
            .get(build)
            .cloned()
            .unwrap_or_else(|| tag_commit.as_str().to_owned());
        let game = self
            .signed_game
            .get(build)
            .cloned()
            .unwrap_or_else(|| build_game_line(build).expect("valid build").to_owned());
        Ok(SignedSdkInfo { commit, game })
    }
}

fn sdk_release(commit: &str, surface: bool) -> Value {
    json!({
        "tag_name": format!("sdk-{commit}"),
        "target_commitish": commit,
        "name": "Mod SDK",
        "published_at": "2026-12-20T00:00:00Z",
        "draft": false,
        "prerelease": true,
        "assets": [{"name": if surface { "surface.json" } else { "sdk.json" }, "size": 1}]
    })
}

#[test]
fn offered_builds_keep_every_stable_and_ten_newest_with_surfaces_per_channel() {
    let mut rows = Vec::new();
    let mut tags = BTreeMap::new();
    for i in 1..=14 {
        let tag = format!("26.3-0.1.{i}");
        rows.push(
            json!({"tag_name":tag, "target_commitish":"release/26.3", "name":"Stable",
            "published_at":"2026-11-23T00:00:00Z", "draft":false, "prerelease":false, "assets":[]}),
        );
        tags.insert(tag, Commit::parse(format!("{i:040x}")).unwrap());
        for (channel, title, sequence) in [("nightly", "Nightly", i), ("dev", "Dev", i + 100)] {
            let date = format!("2026-11-{i:02}");
            let short = format!("{sequence:07x}");
            let commit = format!("{short}{}", "0".repeat(33));
            let tag = if channel == "dev" {
                format!("dev-{date}-{short}")
            } else if i == 12 {
                "nightly".to_owned()
            } else {
                format!("nightly-{date}")
            };
            rows.push(json!({"tag_name":tag, "target_commitish":commit, "name":format!("{title} {date} · {short}"),
                "published_at":format!("{date}T00:00:00Z"), "draft":i == 13, "prerelease":true, "assets":[{"name":"sdk.json","size":1}]}));
            tags.insert(tag, Commit::parse(commit.clone()).unwrap());
            rows.push(json!({"tag_name":format!("sdk-{commit}"), "target_commitish":commit, "name":"Mod SDK",
                "published_at":format!("{date}T00:00:00Z"), "draft":false, "prerelease":true,
                "assets":[{"name":if i == 14 { "sdk.json" } else { "surface.json" }, "size":1}]}));
        }
    }
    let considered = select(&Recorded {
        list: json!(rows),
        tags,
        signed_commit: BTreeMap::new(),
        signed_game: BTreeMap::new(),
    })
    .unwrap();
    let mut selected: Vec<_> = considered
        .iter()
        .filter_map(|row| match &row.outcome {
            Outcome::Offered(build) => Some(build),
            Outcome::Declined(_) => None,
        })
        .collect();
    selected.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    for build in &selected {
        assert_eq!(build.game.as_ref().map(GameVersion::as_str), Some("26.3"));
    }
    for (channel, offset) in [("nightly", 0), ("dev", 100)] {
        let wanted: Vec<_> = (3..=12)
            .map(|i| format!("{channel}-2026-11-{i:02}-{:07x}", i + offset))
            .collect();
        let got: Vec<_> = selected
            .iter()
            .map(|row| row.id.as_str())
            .filter(|id| id.starts_with(channel))
            .collect();
        assert_eq!(got, wanted);
    }
    assert_eq!(
        selected
            .iter()
            .filter(|row| row.id.as_str().starts_with("26.3-"))
            .count(),
        14
    );
    let declined = |tag: &str| {
        let row = considered.iter().find(|row| row.tag == tag).unwrap();
        match &row.outcome {
            Outcome::Declined(why) => why.clone(),
            Outcome::Offered(build) => panic!("{tag} offered as {}", build.id.as_str()),
        }
    };
    assert!(declined("nightly-2026-11-02").contains("ten newest"));
    assert!(declined("dev-2026-11-14-0000072").contains("no SDK release"));
    assert!(declined(&format!("sdk-{:07x}{}", 14, "0".repeat(33))).contains("not a game build"));
    assert!(
        !considered
            .iter()
            .any(|row| row.tag == "dev-2026-11-13-0000071")
    );
}

#[test]
fn stable_builds_span_all_mc_lines_and_reject_invalid_mc_versions() {
    let c1 = format!("{:040x}", 1);
    let c2 = format!("{:040x}", 2);
    let c3 = format!("{:040x}", 3);
    let mut rows = Vec::new();
    let mut tags = BTreeMap::new();
    for (tag, target, commit) in [
        ("26.3-0.1.0", "release/26.3", &c1),
        ("26.4-0.1.0", c2.as_str(), &c2),
        ("26.4.1-0.1.0", c3.as_str(), &c3),
    ] {
        rows.push(json!({
            "tag_name": tag,
            "target_commitish": target,
            "name": tag,
            "published_at": "2026-12-20T00:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": []
        }));
        tags.insert(tag.to_owned(), Commit::parse(commit.clone()).unwrap());
    }
    for bad in ["026.4-0.1.0", "26.4.1.2-0.1.0"] {
        rows.push(json!({
            "tag_name": bad,
            "target_commitish": "release",
            "name": bad,
            "published_at": "2026-12-20T00:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": [{"name": "sdk.json", "size": 1}]
        }));
    }
    let considered = select(&Recorded {
        list: json!(rows),
        tags,
        signed_commit: BTreeMap::new(),
        signed_game: BTreeMap::new(),
    })
    .unwrap();
    let offered: BTreeMap<_, _> = considered
        .iter()
        .filter_map(|row| match &row.outcome {
            Outcome::Offered(b) => Some((b.id.as_str(), b.game_line().as_str().to_owned())),
            Outcome::Declined(_) => None,
        })
        .collect();
    assert_eq!(
        offered,
        BTreeMap::from([
            ("26.3-0.1.0", "26.3".to_owned()),
            ("26.4-0.1.0", "26.4".to_owned()),
            ("26.4.1-0.1.0", "26.4.1".to_owned()),
        ])
    );
    for bad in ["026.4-0.1.0", "26.4.1.2-0.1.0"] {
        let row = considered.iter().find(|r| r.tag == bad).unwrap();
        assert!(matches!(&row.outcome, Outcome::Declined(w) if w == "not a game build"));
    }

    let ls_remote = format!(
        "{c1}\trefs/tags/26.3-0.1.0\n\
         {c2}\trefs/tags/26.4-0.1.0\n\
         {c3}\trefs/tags/26.4-0.1.0^{{}}\n\
         {c3}\trefs/tags/26.4.1-0.1.0\n\
         {c1}\trefs/tags/nightly\n\
         {c1}\trefs/tags/nightly-26.4\n\
         {c2}\trefs/tags/nightly-26.4^{{}}\n\
         {c2}\trefs/tags/dev-26.4-2026-12-20-1a2b3c4\n\
         {c2}\trefs/tags/sdk-{c2}\n\
         {c1}\trefs/tags/v2026.10.19\n\
         {c1}\trefs/tags/launcher@1.0.0\n\
         {c2}\trefs/tags/026.4-0.1.0\n\
         {c2}\trefs/tags/26.4.1.2-0.1.0\n"
    );
    let parsed = parse_tag_refs(&ls_remote).unwrap();
    assert_eq!(parsed.len(), 6);
    assert_eq!(parsed["26.3-0.1.0"].as_str(), c1);
    assert_eq!(parsed["26.4-0.1.0"].as_str(), c3);
    assert_eq!(parsed["26.4.1-0.1.0"].as_str(), c3);
    assert_eq!(parsed["nightly"].as_str(), c1);
    assert_eq!(parsed["nightly-26.4"].as_str(), c2);
    assert_eq!(parsed["dev-26.4-2026-12-20-1a2b3c4"].as_str(), c2);
}

#[test]
fn per_game_channel_rolling_cap_prevents_cross_version_eviction() {
    let mut rows = Vec::new();
    let mut tags = BTreeMap::new();
    for i in 1..=12u32 {
        let date = format!("2026-12-{i:02}");
        // 12 nightlies on 26.3 (mix of legacy and versioned).
        let short_263 = format!("{:07x}", 0x100 + i);
        let commit_263 = format!("{short_263}{}", "0".repeat(33));
        let (tag_263, title_263) = if i == 12 {
            (
                "nightly-26.3".to_owned(),
                format!("Nightly 26.3 {date} · {short_263}"),
            )
        } else if i == 11 {
            (
                "nightly".to_owned(),
                format!("Nightly {date} · {short_263}"),
            )
        } else {
            (
                format!("nightly-{date}"),
                format!("Nightly {date} · {short_263}"),
            )
        };
        rows.push(
            json!({"tag_name": tag_263, "target_commitish": commit_263, "name": title_263,
            "published_at": format!("{date}T00:00:00Z"), "draft": false, "prerelease": true,
            "assets": [{"name": "sdk.json", "size": 1}]}),
        );
        tags.insert(tag_263, Commit::parse(commit_263.clone()).unwrap());
        rows.push(sdk_release(&commit_263, true));

        // 12 nightlies on 26.4.
        let short_264n = format!("{:07x}", 0x200 + i);
        let commit_264n = format!("{short_264n}{}", "0".repeat(33));
        let tag_264n = if i == 12 {
            "nightly-26.4".to_owned()
        } else {
            format!("nightly-26.4-{date}")
        };
        rows.push(
            json!({"tag_name": tag_264n, "target_commitish": commit_264n,
            "name": format!("Nightly 26.4 {date} · {short_264n}"),
            "published_at": format!("{date}T00:00:00Z"), "draft": false, "prerelease": true,
            "assets": [{"name": "sdk.json", "size": 1}]}),
        );
        tags.insert(tag_264n, Commit::parse(commit_264n.clone()).unwrap());
        rows.push(sdk_release(&commit_264n, true));

        // 12 devs on 26.4.
        let short_264d = format!("{:07x}", 0x300 + i);
        let commit_264d = format!("{short_264d}{}", "0".repeat(33));
        let tag_264d = format!("dev-26.4-{date}-{short_264d}");
        rows.push(json!({"tag_name": tag_264d,
            "target_commitish": commit_264d,
            "name": format!("Dev 26.4 {date} · {short_264d}"),
            "published_at": format!("{date}T00:00:00Z"), "draft": false, "prerelease": true,
            "assets": [{"name": "sdk.json", "size": 1}]}));
        tags.insert(tag_264d, Commit::parse(commit_264d.clone()).unwrap());
        rows.push(sdk_release(&commit_264d, true));
    }
    // Additional 26.4.1 nightly/dev and 26.3 versioned/legacy devs coexist cleanly.
    for (tag, title, short) in [
        (
            "nightly-26.4.1",
            "Nightly 26.4.1 2026-12-20 · 0000401",
            "0000401",
        ),
        (
            "dev-26.4.1-2026-12-20-0000402",
            "Dev 26.4.1 2026-12-20 · 0000402",
            "0000402",
        ),
        (
            "dev-26.3-2026-12-20-0000403",
            "Dev 26.3 2026-12-20 · 0000403",
            "0000403",
        ),
        (
            "dev-2026-12-19-0000404",
            "Dev 2026-12-19 · 0000404",
            "0000404",
        ),
    ] {
        let commit = format!("{short}{}", "0".repeat(33));
        rows.push(
            json!({"tag_name": tag, "target_commitish": commit, "name": title,
            "published_at": "2026-12-20T00:00:00Z", "draft": false, "prerelease": true,
            "assets": [{"name": "sdk.json", "size": 1}]}),
        );
        tags.insert(tag.to_owned(), Commit::parse(commit.clone()).unwrap());
        rows.push(sdk_release(&commit, true));
    }

    let considered = select(&Recorded {
        list: json!(rows),
        tags,
        signed_commit: BTreeMap::new(),
        signed_game: BTreeMap::new(),
    })
    .unwrap();
    let offered: Vec<_> = considered
        .iter()
        .filter_map(|row| match &row.outcome {
            Outcome::Offered(b) => Some(b),
            Outcome::Declined(_) => None,
        })
        .collect();
    let count = |game: &str, ch: Channel| {
        offered
            .iter()
            .filter(|b| b.game_line().as_str() == game && Channel::of(b.id.as_str()) == Some(ch))
            .count()
    };
    assert_eq!(count("26.3", Channel::Nightly), 10);
    assert_eq!(count("26.4", Channel::Nightly), 10);
    assert_eq!(count("26.4", Channel::Dev), 10);
    assert_eq!(count("26.4.1", Channel::Nightly), 1);
    assert_eq!(count("26.4.1", Channel::Dev), 1);
    assert_eq!(count("26.3", Channel::Dev), 2);
    for old in [
        "nightly-2026-12-02",
        "nightly-26.4-2026-12-02",
        "dev-26.4-2026-12-02-0000302",
    ] {
        let row = considered.iter().find(|r| r.tag == old).unwrap();
        assert!(matches!(&row.outcome, Outcome::Declined(w) if w.contains("ten newest")));
    }
}

#[test]
fn tag_and_title_game_or_date_mismatches_are_rejected() {
    let commit = "1a2b3c4000000000000000000000000000000002";
    for (tag, title) in [
        ("nightly-26.4", "Nightly 26.3 2026-12-20 · 1a2b3c4"),
        ("nightly-26.4", "Nightly 2026-12-20 · 1a2b3c4"),
        ("nightly", "Nightly 26.3 2026-12-20 · 1a2b3c4"),
        (
            "nightly-26.4-2026-12-20",
            "Nightly 26.4 2026-12-19 · 1a2b3c4",
        ),
        ("dev-26.4-2026-12-20-1a2b3c4", "Dev 2026-12-20 · 1a2b3c4"),
    ] {
        let err = select(&Recorded {
            list: json!([
                {"tag_name": tag, "target_commitish": commit, "name": title,
                 "published_at": "2026-12-20T00:00:00Z", "draft": false, "prerelease": true, "assets": []},
                sdk_release(commit, true),
            ]),
            tags: BTreeMap::from([(tag.to_owned(), Commit::parse(commit.to_owned()).unwrap())]),
            signed_commit: BTreeMap::new(),
            signed_game: BTreeMap::new(),
        })
        .unwrap_err();
        assert!(
            err.contains("do not match the title's build"),
            "{tag} / {title}: {err}"
        );
    }
}

#[test]
fn build_and_offered_serde_accepts_legacy_without_game_and_rejects_mismatch() {
    let commit = "1a2b3c4000000000000000000000000000000002";
    let sha = "a".repeat(64);
    let legacy_build: Build = serde_json::from_value(json!({
        "id": "nightly-2026-12-20-1a2b3c4",
        "commit": commit
    }))
    .unwrap();
    assert_eq!(legacy_build.game, None);
    assert_eq!(legacy_build.game_line().as_str(), "26.3");
    assert!(
        !serde_json::to_string(&legacy_build)
            .unwrap()
            .contains("\"game\"")
    );

    let legacy_offered: Offered = serde_json::from_value(json!({
        "id": "26.4-0.1.0",
        "commit": commit,
        "surface": sha
    }))
    .unwrap();
    assert_eq!(legacy_offered.game, None);
    assert_eq!(legacy_offered.game_line().as_str(), "26.4");

    let explicit_build: Build = serde_json::from_value(json!({
        "id": "nightly-26.4-2026-12-20-1a2b3c4",
        "commit": commit,
        "game": "26.4"
    }))
    .unwrap();
    assert_eq!(explicit_build.game_line().as_str(), "26.4");
    assert!(
        serde_json::to_string(&explicit_build)
            .unwrap()
            .contains("\"game\":\"26.4\"")
    );

    for bad in [
        json!({"id": "nightly-26.4-2026-12-20-1a2b3c4", "commit": commit, "game": "26.3"}),
        json!({"id": "nightly-2026-12-20-1a2b3c4", "commit": commit, "game": "26.4"}),
        json!({"id": "26.4-0.1.0", "commit": commit, "game": "26.3"}),
        json!({"id": "26.4-0.1.0", "commit": commit, "extra": true}),
    ] {
        assert!(serde_json::from_value::<Build>(bad).is_err());
    }
    assert!(
        serde_json::from_value::<Offered>(json!({
            "id": "nightly-26.4-2026-12-20-1a2b3c4",
            "commit": commit,
            "surface": sha,
            "game": "26.3"
        }))
        .is_err()
    );
}

#[test]
fn build_whose_signed_descriptor_names_another_commit_or_game_is_refused() {
    let made_from = format!("{:040x}", 1);
    let moved_to = format!("{:040x}", 2);
    let short = &moved_to[..7];
    let dev_tag = format!("dev-26.4-2026-11-02-{short}");
    let stable = json!({"tag_name":"26.4-0.1.0", "target_commitish":moved_to, "name":"Stable",
        "published_at":"2026-11-23T00:00:00Z", "draft":false, "prerelease":false, "assets":[]});
    let dev = json!({"tag_name":dev_tag, "target_commitish":moved_to,
        "name":format!("Dev 26.4 2026-11-02 · {short}"), "published_at":"2026-11-02T00:00:00Z",
        "draft":false, "prerelease":true, "assets":[]});
    for (release, id) in [(stable, "26.4-0.1.0".to_owned()), (dev, dev_tag.clone())] {
        let source = |signed_commit: &str, signed_game: &str| Recorded {
            list: json!([
                release,
                sdk_release(&made_from, true),
                sdk_release(&moved_to, true)
            ]),
            tags: BTreeMap::from([
                (
                    "26.4-0.1.0".to_owned(),
                    Commit::parse(moved_to.clone()).unwrap(),
                ),
                (dev_tag.clone(), Commit::parse(moved_to.clone()).unwrap()),
            ]),
            signed_commit: BTreeMap::from([(id.clone(), signed_commit.to_owned())]),
            signed_game: BTreeMap::from([(id.clone(), signed_game.to_owned())]),
        };
        let considered = select(&source(&moved_to, "26.4")).unwrap();
        assert!(matches!(&considered[..], [row] if matches!(row.outcome, Outcome::Offered(_))));
        let commit_err = select(&source(&made_from, "26.4")).unwrap_err();
        assert!(commit_err.contains("names another commit"), "{commit_err}");
        let game_err = select(&source(&moved_to, "26.3")).unwrap_err();
        assert!(
            game_err.contains("26.3") && game_err.contains("26.4"),
            "{game_err}"
        );
    }
}

#[test]
fn signed_descriptor_commit_mismatch_with_matching_short_prefix_is_refused() {
    let target = "1a2b3c4000000000000000000000000000000002";
    let same_prefix = "1a2b3c4000000000000000000000000000000099";
    let cases = [
        (
            "26.4-0.1.0",
            json!({"tag_name":"26.4-0.1.0", "target_commitish":target, "name":"26.4-0.1.0",
                "published_at":"2026-12-20T00:00:00Z", "draft":false, "prerelease":false, "assets":[]}),
        ),
        (
            "nightly-26.4-2026-12-20-1a2b3c4",
            json!({"tag_name":"nightly-26.4", "target_commitish":target, "name":"Nightly 26.4 2026-12-20 · 1a2b3c4",
                "published_at":"2026-12-20T00:00:00Z", "draft":false, "prerelease":true, "assets":[]}),
        ),
        (
            "dev-26.4-2026-12-20-1a2b3c4",
            json!({"tag_name":"dev-26.4-2026-12-20-1a2b3c4", "target_commitish":target, "name":"Dev 26.4 2026-12-20 · 1a2b3c4",
                "published_at":"2026-12-20T00:00:00Z", "draft":false, "prerelease":true, "assets":[]}),
        ),
    ];
    for (id, release) in cases {
        let err = select(&Recorded {
            list: json!([release, sdk_release(target, true)]),
            tags: BTreeMap::from([
                (
                    "26.4-0.1.0".to_owned(),
                    Commit::parse(target.to_owned()).unwrap(),
                ),
                (
                    "nightly-26.4".to_owned(),
                    Commit::parse(target.to_owned()).unwrap(),
                ),
                (
                    "dev-26.4-2026-12-20-1a2b3c4".to_owned(),
                    Commit::parse(target.to_owned()).unwrap(),
                ),
            ]),
            signed_commit: BTreeMap::from([(id.to_owned(), same_prefix.to_owned())]),
            signed_game: BTreeMap::new(),
        })
        .unwrap_err();
        assert!(err.contains("names another commit"), "{id}: {err}");
    }
}

#[test]
fn f94_target_commitish_disagreeing_with_tag_commit_is_rejected() {
    let tag_commit = "1a2b3c4000000000000000000000000000000002";
    let same_prefix = "1a2b3c4000000000000000000000000000000099";
    let other = "0c02067000000000000000000000000000000001";
    let dev = "dev-26.4-2026-12-20-1a2b3c4";
    for (tag, title, prerelease, bad_targets) in [
        (
            "nightly-26.4",
            "Nightly 26.4 2026-12-20 · 1a2b3c4",
            true,
            [same_prefix, other, "nightly/26.4", "main"].as_slice(),
        ),
        (
            "nightly",
            "Nightly 2026-12-20 · 1a2b3c4",
            true,
            [same_prefix, "main"].as_slice(),
        ),
        (
            dev,
            "Dev 26.4 2026-12-20 · 1a2b3c4",
            true,
            [same_prefix, other, "dev/26.4", "main"].as_slice(),
        ),
        (
            "26.4-0.1.0",
            "26.4-0.1.0",
            false,
            [same_prefix, other, "release/26.4", "main"].as_slice(),
        ),
        (
            "26.3-0.1.0",
            "26.3-0.1.0",
            false,
            [same_prefix, "release/26.4"].as_slice(),
        ),
    ] {
        for &target in bad_targets {
            let err = select(&Recorded {
                list: json!([
                    {
                        "tag_name": tag,
                        "target_commitish": target,
                        "name": title,
                        "published_at": "2026-12-20T00:00:00Z",
                        "draft": false,
                        "prerelease": prerelease,
                        "assets": [{"name": "sdk.json", "size": 1}]
                    },
                    sdk_release(tag_commit, true),
                    sdk_release(same_prefix, true),
                ]),
                tags: BTreeMap::from([(
                    tag.to_owned(),
                    Commit::parse(tag_commit.to_owned()).unwrap(),
                )]),
                signed_commit: BTreeMap::new(),
                signed_game: BTreeMap::new(),
            })
            .unwrap_err();
            assert!(err.contains("target_commitish"), "{tag} / {target}: {err}");
        }
    }
    let missing_tag_err = select(&Recorded {
        list: json!([
            {
                "tag_name": "nightly-26.4",
                "target_commitish": tag_commit,
                "name": "Nightly 26.4 2026-12-20 · 1a2b3c4",
                "published_at": "2026-12-20T00:00:00Z",
                "draft": false,
                "prerelease": true,
                "assets": [{"name": "sdk.json", "size": 1}]
            },
            sdk_release(tag_commit, true),
        ]),
        tags: BTreeMap::new(),
        signed_commit: BTreeMap::new(),
        signed_game: BTreeMap::new(),
    })
    .unwrap_err();
    assert!(missing_tag_err.contains("no Git tag"), "{missing_tag_err}");
    for target in ["release/26.3", "main", other] {
        let considered = select(&Recorded {
            list: json!([{
                "tag_name": "26.3-0.1.0",
                "target_commitish": target,
                "name": "26.3-0.1.0",
                "published_at": "2026-12-20T00:00:00Z",
                "draft": false,
                "prerelease": false,
                "assets": []
            }]),
            tags: BTreeMap::from([(
                "26.3-0.1.0".to_owned(),
                Commit::parse(other.to_owned()).unwrap(),
            )]),
            signed_commit: BTreeMap::new(),
            signed_game: BTreeMap::new(),
        })
        .unwrap();
        assert!(matches!(&considered[..], [row] if matches!(row.outcome, Outcome::Offered(_))));
    }
}
