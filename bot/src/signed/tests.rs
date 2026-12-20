use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::{
    index, registry,
    schema::{build_game_line, is_valid_build_v2},
};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/signed-index");
const TWO_PORTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/two-ports");

// TEST-ONLY deterministic L1 contract key and vectors from v3-index-contract.md §6.
const L1_TEST_PUB_FILE: &str = "\
untrusted comment: minisign public key 53554E5249534533
RWRTVU5SSVNFM/KeOw43w0lMTMFs1Bnt3LuaUn4qoxpbs4SRdVX1LEmh
";

const V2_SERIAL_100_JSON: &str = r#"{
  "schema": 2,
  "serial": 100,
  "generated": "2026-12-20T00:00:00Z",
  "builds": [
    {
      "id": "26.3-0.1.0",
      "commit": "0c02067000000000000000000000000000000001"
    },
    {
      "id": "nightly-2026-12-20-0c02067",
      "commit": "0c02067000000000000000000000000000000001"
    },
    {
      "id": "dev-2026-12-20-0c02067",
      "commit": "0c02067000000000000000000000000000000001"
    }
  ],
  "categories": [
    {
      "id": "utility",
      "icon": "wrench",
      "kinds": [
        "mod",
        "native-mod"
      ]
    }
  ],
  "projects": [
    {
      "id": "Ab3dE9xQ",
      "slug": "wayfinder",
      "mod": "wayfinder",
      "kind": "native-mod",
      "name": "Wayfinder",
      "summary": "Find your way across Minecraft lines.",
      "description": "Legacy v2 projection fixture.",
      "authors": [
        "Example"
      ],
      "owners": [
        "Example"
      ],
      "license": "MIT",
      "icon": "pages/Ab3dE9xQ/icon.png",
      "screenshots": [
        {
          "path": "pages/Ab3dE9xQ/map.png",
          "caption": "Map display."
        }
      ],
      "categories": [
        "utility"
      ],
      "repository": {
        "id": 123456789,
        "name": "example/wayfinder",
        "path": "."
      },
      "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml",
      "releases": [
        {
          "version": "1.0.0",
          "published": "2026-12-20",
          "sunrise": "26.3-0.1.0",
          "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml@refs/tags/release-v1",
          "fits": [
            "26.3-0.1.0",
            "nightly-2026-12-20-0c02067",
            "dev-2026-12-20-0c02067"
          ],
          "does_not_fit": [],
          "file": {
            "url": "https://github.com/example/wayfinder/releases/download/v1.0.0/wayfinder-1.0.0.smod",
            "size": 123456,
            "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "attestation": "https://github.com/example/wayfinder/releases/download/v1.0.0/wayfinder-1.0.0.smod.sigstore.json"
          },
          "dependencies": []
        }
      ]
    }
  ],
  "collections": [],
  "revoked": []
}
"#;

const V3_SERIAL_100_JSON: &str = r#"{
  "schema": 3,
  "serial": 100,
  "generated": "2026-12-20T00:00:00Z",
  "builds": [
    {
      "id": "26.3-0.1.0",
      "commit": "0c02067000000000000000000000000000000001",
      "game": "26.3"
    },
    {
      "id": "nightly-2026-12-20-0c02067",
      "commit": "0c02067000000000000000000000000000000001",
      "game": "26.3"
    },
    {
      "id": "nightly-26.3-2026-12-20-0c02067",
      "commit": "0c02067000000000000000000000000000000001",
      "game": "26.3"
    },
    {
      "id": "dev-2026-12-20-0c02067",
      "commit": "0c02067000000000000000000000000000000001",
      "game": "26.3"
    },
    {
      "id": "dev-26.3-2026-12-20-0c02067",
      "commit": "0c02067000000000000000000000000000000001",
      "game": "26.3"
    },
    {
      "id": "26.4-0.1.0",
      "commit": "1a2b3c4000000000000000000000000000000002",
      "game": "26.4"
    },
    {
      "id": "nightly-26.4-2026-12-20-1a2b3c4",
      "commit": "1a2b3c4000000000000000000000000000000002",
      "game": "26.4"
    },
    {
      "id": "dev-26.4-2026-12-20-1a2b3c4",
      "commit": "1a2b3c4000000000000000000000000000000002",
      "game": "26.4"
    },
    {
      "id": "26.4.1-0.1.0",
      "commit": "2b3c4d5000000000000000000000000000000003",
      "game": "26.4.1"
    },
    {
      "id": "nightly-26.4.1-2026-12-20-2b3c4d5",
      "commit": "2b3c4d5000000000000000000000000000000003",
      "game": "26.4.1"
    },
    {
      "id": "dev-26.4.1-2026-12-20-2b3c4d5",
      "commit": "2b3c4d5000000000000000000000000000000003",
      "game": "26.4.1"
    }
  ],
  "categories": [
    {
      "id": "utility",
      "icon": "wrench",
      "kinds": [
        "mod",
        "native-mod"
      ]
    }
  ],
  "projects": [
    {
      "id": "Ab3dE9xQ",
      "slug": "wayfinder",
      "mod": "wayfinder",
      "kind": "native-mod",
      "name": "Wayfinder",
      "summary": "Find your way across Minecraft lines.",
      "description": "Multi-line Wayfinder fixture for v3 index verification.",
      "authors": [
        "Example"
      ],
      "owners": [
        "Example"
      ],
      "license": "MIT",
      "icon": "pages/Ab3dE9xQ/icon.png",
      "screenshots": [
        {
          "path": "pages/Ab3dE9xQ/map.png",
          "caption": "Map display."
        }
      ],
      "categories": [
        "utility"
      ],
      "repository": {
        "id": 123456789,
        "name": "example/wayfinder",
        "path": "."
      },
      "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml",
      "releases": [
        {
          "version": "1.0.0",
          "published": "2026-12-20",
          "sunrise": "26.3-0.1.0",
          "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml@refs/tags/release-v1",
          "fits": [
            "26.3-0.1.0",
            "nightly-2026-12-20-0c02067",
            "nightly-26.3-2026-12-20-0c02067",
            "dev-2026-12-20-0c02067",
            "dev-26.3-2026-12-20-0c02067"
          ],
          "does_not_fit": [
            "26.4-0.1.0",
            "nightly-26.4-2026-12-20-1a2b3c4"
          ],
          "dependency_unavailable": [
            {
              "build": "dev-26.4-2026-12-20-1a2b3c4",
              "mod": "map_markers"
            }
          ],
          "file": {
            "url": "https://github.com/example/wayfinder/releases/download/v1.0.0/wayfinder-1.0.0.smod",
            "size": 123456,
            "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "attestation": "https://github.com/example/wayfinder/releases/download/v1.0.0/wayfinder-1.0.0.smod.sigstore.json"
          },
          "dependencies": []
        },
        {
          "version": "2.0.0",
          "published": "2026-12-20",
          "sunrise": "nightly-26.4-2026-12-20-1a2b3c4",
          "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml@refs/tags/release-v2",
          "fits": [
            "26.4-0.1.0",
            "nightly-26.4-2026-12-20-1a2b3c4",
            "dev-26.4-2026-12-20-1a2b3c4",
            "26.4.1-0.1.0",
            "nightly-26.4.1-2026-12-20-2b3c4d5",
            "dev-26.4.1-2026-12-20-2b3c4d5"
          ],
          "does_not_fit": [
            "26.3-0.1.0"
          ],
          "file": {
            "url": "https://github.com/example/wayfinder/releases/download/v2.0.0/wayfinder-2.0.0.smod",
            "size": 234567,
            "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "attestation": "https://github.com/example/wayfinder/releases/download/v2.0.0/wayfinder-2.0.0.smod.sigstore.json"
          },
          "dependencies": []
        }
      ]
    }
  ],
  "collections": [],
  "revoked": []
}
"#;

const V3_SERIAL_100_SIG: &str = "\
untrusted comment: signature from deterministic v3 contract test key
RURTVU5SSVNFMxBWjPu9qUgujUTBld/cuyhjUbJuF+NzXMSa8FJP1vlC2rHI7WEL1rXTAtJ2W6LMyDS6GnZXYFUrYya5DFfIfgk=
trusted comment: Sunrise mod registry v3
MREqz9e6pWUOmeQxfK36xYzO7+JniCxN46CJrzzuZeyzCyocKCmGEWOWZ+j2NRlPER4mrKZ77DmDf9+YAlPxAw==
";

const V3_SERIAL_101_SIG: &str = "\
untrusted comment: signature from deterministic v3 contract test key
RURTVU5SSVNFM0ydBADX8DQSDtBjRiquditRaRYBiLjQc9B8P57+5PGkFsdnmGKvNrqQZCwPa1FVzn9L2ZMTLtjifTHUPwXoaAM=
trusted comment: Sunrise mod registry v3
vuaIqRsxCrvLDBr/O/kFTAOZN7EkR36j6/Q+tFnGnvSwSoq3zULNt22OzYnjLU1FH3nA7I+4xRdHEiejqcZpCw==
";

const V3_SERIAL_99_SIG: &str = "\
untrusted comment: signature from deterministic v3 contract test key
RURTVU5SSVNFMxul7qYzcWZ0d1H2C0mbBRarsuodcLo7Dlw5WLqXdeAxy9/kRedbzl3P5AKemPaLe5/qrt8CTs45tg+PRiJZ+Aw=
trusted comment: Sunrise mod registry v3
uZkwne3XNrXWVMtlt17eNoFAIAdVxSTzHUK7/6iGVoWIatuzkKT/clt3IK1BiN+ySNYGQQ3+H+0bMk/m6HftBw==
";

const V2_SERIAL_100_SIG: &str = "\
untrusted comment: signature from deterministic v3 contract test key
RURTVU5SSVNFMwlGS4YmkWq543rc0TqyUE+fRfNulq8WBTsgwbZlwH4onLRUU7zmWdD8Vp9TiQD1TaRQUZEU26y9viag988DPQ4=
trusted comment: Sunrise mod registry v2
UZiClxH678xe9vvHzCIHMXj71Ndl1iCDbuuu6YsriNeoj6S5aijcd+tA/YQNRK3fVdHknX8dUcsW/LL6oynjCQ==
";

const V3_WRONG_DOMAIN_SIG: &str = "\
untrusted comment: signature from deterministic v3 contract test key
RURTVU5SSVNFM6DaUjf8vMHwicdustBT0iicpJA1bkmJg9wXqXDU99bGR5Jbd/vKnEquLaVgaUXEmUlmRx2FU7YeR3sOkshxrwc=
trusted comment: Sunrise mod registry v2
2fkTO6wWC9/Wg21/bcFdt6zQwf6OWnjeUTYzpzTXPa442KERYOYitJEGq0imBL6nlsFCOmjsRBd9s4HqI3E/Ag==
";

const V2_SIGNED_AS_V3_SIG: &str = "\
untrusted comment: signature from deterministic v3 contract test key
RURTVU5SSVNFM2eS22gh4MlfUwXXjIkKmAvdTC7rn35UBKXz/e8Wr4/ZcugXZKcLn44lUIFrz2w8mrWm952Y0p3AIE2xiWyv4Qs=
trusted comment: Sunrise mod registry v3
zr5m4jN1ZzljXdZFQ6JKj8YdYB12nKYhxtCePUtv8Yaf+r0BHEgosq6J/XS9E8gxau0L3qhm2l+oqiutzL7CBA==
";

fn scratch_dir() -> tempfile::TempDir {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

#[test]
fn minisign_fixture_round_trips_over_exact_index_bytes() {
    let root = Path::new(FIXTURE);
    let expected = fs::read(root.join("index.json")).unwrap();
    let verified = index_signature::verified_bytes(
        &root.join("index.json"),
        &root.join("index.json.minisig"),
        &root.join("index-key.pub"),
    )
    .unwrap();
    assert_eq!(verified, expected);
}

#[test]
fn minisign_refuses_an_index_with_modified_whitespace() {
    let root = Path::new(FIXTURE);
    let mut body = fs::read(root.join("index.json")).unwrap();
    body.push(b' ');
    let dir = scratch_dir();
    let tampered = dir.path().join("index.json");
    fs::write(&tampered, body).unwrap();
    let error = index_signature::verified_bytes(
        &tampered,
        &root.join("index.json.minisig"),
        &root.join("index-key.pub"),
    )
    .err()
    .unwrap();
    assert!(
        error.contains("index signature verification failed"),
        "{error}"
    );
}

#[test]
fn index_signature_enforces_size_limits_and_four_line_lf_framing() {
    let dir = scratch_dir();
    let key = dir.path().join("test.pub");
    let valid_index = dir.path().join("v2.json");
    let valid_sig = dir.path().join("v2.json.minisig");
    fs::write(&key, L1_TEST_PUB_FILE).unwrap();
    fs::write(&valid_index, V2_SERIAL_100_JSON).unwrap();
    fs::write(&valid_sig, V2_SERIAL_100_SIG).unwrap();

    let big_sig = dir.path().join("big.minisig");
    fs::write(
        &big_sig,
        vec![b'a'; index_signature::MAX_SIGNATURE as usize + 1],
    )
    .unwrap();
    let err = index_signature::verified_bytes(&valid_index, &big_sig, &key)
        .err()
        .unwrap();
    assert!(err.contains("index signature exceeds"), "{err}");

    let big_index = dir.path().join("big.json");
    fs::File::create(&big_index)
        .unwrap()
        .set_len(index_signature::MAX_INDEX + 1)
        .unwrap();
    let err = index_signature::verified_bytes(&big_index, &valid_sig, &key)
        .err()
        .unwrap();
    assert!(err.contains("index exceeds"), "{err}");

    for (name, bad_sig) in [
        (
            "no-trailing-lf",
            V2_SERIAL_100_SIG.trim_end_matches('\n').to_owned(),
        ),
        ("crlf", V2_SERIAL_100_SIG.replace('\n', "\r\n")),
        ("extra-lf", format!("{V2_SERIAL_100_SIG}\n")),
    ] {
        let sig_path = dir.path().join(format!("{name}.minisig"));
        fs::write(&sig_path, bad_sig).unwrap();
        let err = index_signature::verified_bytes(&valid_index, &sig_path, &key)
            .err()
            .unwrap();
        assert!(
            err.contains("expected 4 LF-terminated lines"),
            "{name}: {err}"
        );
    }

    let oversized = vec![b' '; index_signature::MAX_INDEX as usize + 1];
    let err = parse_and_validate_catalog(&oversized, SCHEMA_V2)
        .err()
        .unwrap();
    assert!(err.contains("index exceeds"), "{err}");
}

#[test]
fn l1_contract_vectors_enforce_v2_v3_domain_separation() {
    let dir = scratch_dir();
    let key = dir.path().join("test.pub");
    fs::write(&key, L1_TEST_PUB_FILE).unwrap();

    let v3_101 = V3_SERIAL_100_JSON
        .replacen("\"serial\": 100,", "\"serial\": 101,", 1)
        .replacen("2026-12-20T00:00:00Z", "2026-12-20T01:00:00Z", 1);
    let v3_99 = V3_SERIAL_100_JSON
        .replacen("\"serial\": 100,", "\"serial\": 99,", 1)
        .replacen("2026-12-20T00:00:00Z", "2026-12-19T23:00:00Z", 1);

    let (v3_sha, v2_sha) = (
        "311b3db9396a59f163ecaed3a5f42578b197c4f97b3bb44e827d931a47455b39",
        "3fc78b9cd7e05e7efbdeb322074adcc4168ed029253d95f86288d14f8502dd96",
    );
    let check_vec = |name, json: &str, sig, sha, expect_v2, expect_v3| {
        assert_eq!(
            sunrise_release_sign::sha256_hex(json.as_bytes()),
            sha,
            "{name}"
        );
        let json_path = dir.path().join(format!("{name}.json"));
        let sig_path = dir.path().join(format!("{name}.json.minisig"));
        fs::write(&json_path, json).unwrap();
        fs::write(&sig_path, sig).unwrap();
        let v2_res = verify(&json_path, &sig_path, &key);
        let v3_res = verify_v3(&json_path, &sig_path, &key);
        assert_eq!(v2_res.is_ok(), expect_v2, "{name} v2: {:?}", v2_res.err());
        assert_eq!(v3_res.is_ok(), expect_v3, "{name} v3: {:?}", v3_res.err());
        if let Ok(c) = v2_res {
            assert_eq!((c.schema, c.builds.len()), (SCHEMA_V2, 3));
        }
        if let Ok(c) = v3_res {
            assert_eq!((c.schema, c.builds.len()), (SCHEMA_V3, 11));
        }
    };
    check_vec(
        "v3-serial-100",
        V3_SERIAL_100_JSON,
        V3_SERIAL_100_SIG,
        v3_sha,
        false,
        true,
    );
    check_vec(
        "v3-serial-101",
        v3_101.as_str(),
        V3_SERIAL_101_SIG,
        "17c94d4e3302faa0a606ade0298f69a6fc1eeb8f39b875cfdd956664de925c63",
        false,
        true,
    );
    check_vec(
        "v3-serial-99",
        v3_99.as_str(),
        V3_SERIAL_99_SIG,
        "bfbe73b3f4016af10b9de8105f73f334622b84dfe55f63bdf4640d50ff286fc2",
        false,
        true,
    );
    check_vec(
        "v2-serial-100",
        V2_SERIAL_100_JSON,
        V2_SERIAL_100_SIG,
        v2_sha,
        true,
        false,
    );
    check_vec(
        "v3-wrong-domain",
        V3_SERIAL_100_JSON,
        V3_WRONG_DOMAIN_SIG,
        v3_sha,
        false,
        false,
    );
    check_vec(
        "v2-signed-as-v3",
        V2_SERIAL_100_JSON,
        V2_SIGNED_AS_V3_SIG,
        v2_sha,
        false,
        false,
    );
}

fn mutated(base: &str, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut doc: Value = serde_json::from_str(base).unwrap();
    edit(&mut doc);
    serde_json::to_vec(&doc).unwrap()
}

fn reject_v2(expected: &str, edit: impl FnOnce(&mut Value)) {
    let err = parse_and_validate_catalog(&mutated(V2_SERIAL_100_JSON, edit), SCHEMA_V2)
        .err()
        .unwrap();
    assert!(err.contains(expected), "expected {expected:?}, got {err}");
}

fn reject_v3(expected: &str, edit: impl FnOnce(&mut Value)) {
    let err = parse_and_validate_catalog(&mutated(V3_SERIAL_100_JSON, edit), SCHEMA_V3)
        .err()
        .unwrap();
    assert!(err.contains(expected), "expected {expected:?}, got {err}");
}

#[test]
fn catalog_validation_rejects_bad_v3_game_and_v2_violations() {
    reject_v3("missing required game line", |d| {
        d["builds"][5].as_object_mut().unwrap().remove("game");
    });
    reject_v3("missing required game line", |d| {
        d["builds"][5]["game"] = Value::Null;
    });
    reject_v3("declares game 26.3, expected 26.4", |d| {
        d["builds"][6]["game"] = json!("26.3");
    });
    reject_v3("declares game 26.4, expected 26.3", |d| {
        d["builds"][1]["game"] = json!("26.4");
    });
    reject_v2("must not include game in schema 2", |d| {
        d["builds"][0]["game"] = json!("26.3");
    });
    reject_v2("must not include game in schema 2", |d| {
        d["builds"][0]["game"] = Value::Null;
    });
    reject_v2("is not valid in schema 2", |d| {
        d["builds"].as_array_mut().unwrap().push(json!({
            "id": "nightly-26.4-2026-12-20-1a2b3c4",
            "commit": "1a2b3c4000000000000000000000000000000002"
        }));
    });
    reject_v2("is not valid in schema 2", |d| {
        d["projects"][0]["releases"][0]["fits"]
            .as_array_mut()
            .unwrap()
            .push(json!("nightly-26.4-2026-12-20-1a2b3c4"));
    });
    reject_v2("is not valid in schema 2", |d| {
        d["projects"][0]["releases"][0]["sunrise"] = json!("dev-26.4-2026-12-20-1a2b3c4");
    });
    reject_v2("is not valid in schema 2", |d| {
        d["projects"][0]["releases"][0]["does_not_fit"] = json!(["dev-26.4-2026-12-20-1a2b3c4"]);
    });
    reject_v2("is not valid in schema 2", |d| {
        d["projects"][0]["releases"][0]["dependency_unavailable"] =
            json!([{"build": "nightly-26.4.1-2026-12-20-2b3c4d5", "mod": "gamma"}]);
    });
    let err = parse_and_validate_catalog(V2_SERIAL_100_JSON.as_bytes(), 4)
        .err()
        .unwrap();
    assert!(err.contains("unsupported registry schema 4"), "{err}");
}

#[test]
fn catalog_validation_enforces_launcher_wire_contract() {
    let with_unknown = mutated(V3_SERIAL_100_JSON, |d| {
        d["future_top_level"] = json!(true);
        d["builds"][0]["future_build_field"] = json!("ignored");
    });
    parse_and_validate_catalog(&with_unknown, SCHEMA_V3).expect("unknown fields ignored");

    reject_v3("generated: invalid RFC 3339", |d| {
        d["generated"] = json!("not-a-timestamp")
    });
    reject_v3("generated: invalid RFC 3339", |d| {
        d["generated"] = json!("2026-12-20 00:00:00Z")
    });
    reject_v3("must have at least one release", |d| {
        d["projects"][0]["releases"] = json!([])
    });
    reject_v3("duplicate or conflicting fit entry", |d| {
        d["projects"][0]["releases"][0]["does_not_fit"] = json!(["26.3-0.1.0"]);
    });
    reject_v3("screenshot:", |d| {
        d["projects"][0]["screenshots"][0]["path"] = json!("pages/Ab3dE9xQ/../other/map.png");
    });
    reject_v3("screenshot:", |d| {
        d["projects"][0]["screenshots"][0]["path"] = json!("pages/OtherId1/map.png");
    });
    reject_v3("file.size must be positive", |d| {
        d["projects"][0]["releases"][0]["file"]["size"] = json!(0);
    });
    reject_v3("repository must be positive", |d| {
        d["projects"][0]["releases"][0]["repository"] = json!(0);
    });
    reject_v3("does not match project workflow", |d| {
        d["projects"][0]["releases"][0]["workflow"] =
            json!("other/repo/.github/workflows/r.yml@refs/tags/release-v1");
    });
    reject_v3("undeclared category", |d| {
        d["projects"][0]["categories"] = json!(["unknown"])
    });
    reject_v3("at least two members", |d| {
        d["collections"] = json!([{
            "id": "ColBad01", "name": "Bad", "summary": "One member.",
            "publisher": "example", "icon": "pages/ColBad01/icon.png",
            "members": [{"project": "Ab3dE9xQ", "default": true}]
        }]);
    });
    reject_v3("duplicate takedown row", |d| {
        d["revoked"] = json!([
            {"project": "Retired0", "sha256": null, "reason": "Dup", "date": "2026-12-20"},
            {"project": "Retired0", "sha256": null, "reason": "Dup", "date": "2026-12-20"}
        ]);
    });
}

fn write_project(checkout: &Path, icon: &Path, shot: &Path, p: (&str, &str, &str, u64)) {
    let (id, slug, kind, repo_id) = p;
    let repo_dir = checkout.join("registry/repositories");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(
        repo_dir.join(format!("{repo_id}.toml")),
        format!("name = \"example/{slug}\"\n\n[[package]]\npath = \".\"\nproject = \"{id}\"\n"),
    )
    .unwrap();
    let project_dir = checkout.join("registry/projects").join(id);
    let page_dir = project_dir.join("page");
    fs::create_dir_all(&page_dir).unwrap();
    fs::create_dir_all(project_dir.join("releases")).unwrap();
    fs::write(
        project_dir.join("project.toml"),
        format!(
            "id = \"{id}\"\nslug = \"{slug}\"\nmod = \"{slug}\"\nkind = \"{kind}\"\n\
             owners = [\"Example\"]\nrepository = {repo_id}\npath = \".\"\n\
             workflow = \"sunrise-org/sunrise-mods/.github/workflows/release.yml\"\n\
             registered = \"2026-12-20\"\n"
        ),
    )
    .unwrap();
    fs::write(
        page_dir.join("page.toml"),
        format!(
            "name = \"{slug}\"\nsummary = \"Summary text for {slug} covering multi-line index projection.\"\n\
             description = \"Long description for {slug} verifying that schema 2 safely projects legacy builds and releases while schema 3 publishes the complete multi-line catalogue.\"\n\
             authors = [\"Example\"]\nlicense = \"MIT\"\nicon = \"icon.png\"\n\
             categories = [\"utility\"]\n\n[[screenshots]]\npath = \"map.png\"\ncaption = \"Preview.\"\n"
        ),
    )
    .unwrap();
    fs::copy(icon, page_dir.join("icon.png")).unwrap();
    fs::copy(shot, page_dir.join("map.png")).unwrap();
}

fn write_release(
    checkout: &Path,
    p: (&str, &str, &str, u64),
    ver: &str,
    sunrise: &str,
    sha: &str,
    extra: &str,
) {
    let (id, slug, kind, repo_id) = p;
    let base = format!("https://github.com/example/{slug}/releases/download/v{ver}");
    let body = format!(
        "version = \"{ver}\"\nkind = \"{kind}\"\ntag = \"v{ver}\"\n\
         published = \"2026-12-20T12:00:00Z\"\nsunrise = \"{sunrise}\"\n\
         workflow = \"sunrise-org/sunrise-mods/.github/workflows/release.yml@refs/tags/release-v1\"\n\
         repository = {repo_id}\n\n[file]\nurl = \"{base}/{slug}-{ver}.smod\"\nsize = 12345\nsha256 = \"{sha}\"\n\
         attestation = \"{base}/{slug}-{ver}.smod.sigstore.json\"\n\n[page]\nurl = \"{base}/{slug}-{ver}.page.tar\"\nsize = 1234\n\
         sha256 = \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"\n\
         attestation = \"{base}/{slug}-{ver}.page.tar.sigstore.json\"\n{extra}"
    );
    fs::write(
        checkout.join(format!("registry/projects/{id}/releases/{ver}.toml")),
        body,
    )
    .unwrap();
}

fn write_collection(checkout: &Path, icon: &Path, id: &str, members: &[(&str, bool)]) {
    let dir = checkout.join("registry/collections").join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::copy(icon, dir.join("icon.png")).unwrap();
    let mut toml =
        format!("id = \"{id}\"\nname = \"Collection {id}\"\nsummary = \"Test collection.\"\n");
    for (project, default) in members {
        toml.push_str(&format!("\n[[member]]\nproject = \"{project}\"\n"));
        if !default {
            toml.push_str("default = false\n");
        }
    }
    fs::write(dir.join("collection.toml"), toml).unwrap();
}

#[test]
fn index_write_projects_safe_v2_and_full_v3_across_game_lines() {
    let dir = scratch_dir();
    let checkout = dir.path().join("checkout");
    let reg_dir = checkout.join("registry");
    fs::create_dir_all(reg_dir.join("fit")).unwrap();

    fs::write(
        reg_dir.join("categories.toml"),
        "[[category]]\nid = \"utility\"\nicon = \"wrench\"\nkinds = [\"mod\", \"native-mod\"]\n",
    )
    .unwrap();
    fs::write(
        reg_dir.join("release-workflow.toml"),
        "uses = \"sunrise-org/sunrise-mods/.github/workflows/release.yml@release-v1\"\n",
    )
    .unwrap();
    fs::write(
        reg_dir.join("revoked.toml"),
        "[[revoked]]\nproject = \"Retired0\"\nreason = \"Listing withdrawn.\"\ndate = \"2026-12-20\"\n\n\
         [[revoked]]\nproject = \"Cc33Dd44\"\nsha256 = \"dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd\"\n\
         reason = \"Old v3-only package withdrawn.\"\ndate = \"2026-12-20\"\n",
    )
    .unwrap();

    let icon = Path::new(TWO_PORTS).join("registry/projects/Ab3dE9xQ/page/icon.png");
    let shot = Path::new(TWO_PORTS).join("registry/projects/Ab3dE9xQ/page/map.png");
    let alpha = ("Aa11Bb22", "alpha", "native-mod", 100000001);
    let beta = ("Bb22Cc33", "beta", "mod", 100000002);
    let gamma = ("Cc33Dd44", "gamma", "mod", 100000003);
    for p in [alpha, beta, gamma] {
        write_project(&checkout, &icon, &shot, p);
    }

    let [sha_a1, sha_a2, sha_b1, sha_c1] = ["1", "2", "3", "4"].map(|c| c.repeat(64));
    let dep = "\n[[dependencies]]\nmod = \"gamma\"\nversion = \"^1.0\"\nrequired = true\n";
    write_release(&checkout, alpha, "1.0.0", "26.3-0.1.0", &sha_a1, dep);
    write_release(
        &checkout,
        alpha,
        "2.0.0",
        "nightly-26.4-2026-12-20-1a2b3c4",
        &sha_a2,
        "",
    );
    write_release(&checkout, beta, "1.0.0", "26.4-0.1.0", &sha_b1, "");
    write_release(
        &checkout,
        gamma,
        "1.0.0",
        "nightly-26.3-2026-12-20-0c02067",
        &sha_c1,
        "",
    );

    for (id, members) in [
        (
            "ColKeep1",
            &[("Aa11Bb22", true), ("Bb22Cc33", false), ("Cc33Dd44", false)][..],
        ),
        ("ColDrop1", &[("Aa11Bb22", true), ("Cc33Dd44", false)][..]),
        (
            "ColDrop2",
            &[("Aa11Bb22", false), ("Bb22Cc33", false), ("Cc33Dd44", true)][..],
        ),
    ] {
        write_collection(&checkout, &icon, id, members);
    }

    let [s1, s2, s3, s4, s5, s6, s7, s8] = [1u8, 2, 3, 4, 5, 6, 7, 8].map(|n| format!("{n:064x}"));
    let rules = crate::fit::RULES;

    fs::write(
        reg_dir.join("fit/builds.json"),
        format!(
            r#"[
  {{ "id": "26.3-0.1.0", "commit": "0c02067000000000000000000000000000000001", "surface": "{s1}" }},
  {{ "id": "nightly-2026-12-20-0c02067", "commit": "0c02067000000000000000000000000000000001", "surface": "{s2}" }},
  {{ "id": "nightly-26.3-2026-12-20-0c02067", "commit": "0c02067000000000000000000000000000000001", "surface": "{s3}", "game": "26.3" }},
  {{ "id": "26.4-0.1.0", "commit": "1a2b3c4000000000000000000000000000000002", "surface": "{s4}", "game": "26.4" }},
  {{ "id": "nightly-26.4-2026-12-20-1a2b3c4", "commit": "1a2b3c4000000000000000000000000000000002", "surface": "{s5}", "game": "26.4" }},
  {{ "id": "dev-26.4-2026-12-20-1a2b3c4", "commit": "1a2b3c4000000000000000000000000000000002", "surface": "{s6}", "game": "26.4" }},
  {{ "id": "26.4.1-0.1.0", "commit": "2b3c4d5000000000000000000000000000000003", "surface": "{s7}", "game": "26.4.1" }},
  {{ "id": "nightly-26.4.1-2026-12-20-2b3c4d5", "commit": "2b3c4d5000000000000000000000000000000003", "surface": "{s8}", "game": "26.4.1" }}
]"#
        ),
    )
    .unwrap();

    let fit_block = |ver: &str, pkg: &str, fits: &[(&str, &str)], no: &[(&str, &str)]| {
        let mut s = format!(
            "[[release]]\nversion = \"{ver}\"\npackage = \"{pkg}\"\nrules = {rules}\n[release.fits]\n"
        );
        for (b, h) in fits {
            s.push_str(&format!("\"{b}\" = \"{h}\"\n"));
        }
        s.push_str("[release.does_not_fit]\n");
        for (b, h) in no {
            s.push_str(&format!("\"{b}\" = \"{h}\"\n"));
        }
        s
    };
    let fits_a1 = [
        ("26.3-0.1.0", s1.as_str()),
        ("nightly-2026-12-20-0c02067", s2.as_str()),
        ("nightly-26.3-2026-12-20-0c02067", s3.as_str()),
        ("26.4-0.1.0", s4.as_str()),
        ("nightly-26.4-2026-12-20-1a2b3c4", s5.as_str()),
    ];
    let no_a1 = [
        ("dev-26.4-2026-12-20-1a2b3c4", s6.as_str()),
        ("26.4.1-0.1.0", s7.as_str()),
        ("nightly-26.4.1-2026-12-20-2b3c4d5", s8.as_str()),
    ];
    let fits_a2 = [
        ("26.4-0.1.0", s4.as_str()),
        ("nightly-26.4-2026-12-20-1a2b3c4", s5.as_str()),
        ("26.4.1-0.1.0", s7.as_str()),
        ("nightly-26.4.1-2026-12-20-2b3c4d5", s8.as_str()),
    ];
    fs::write(
        reg_dir.join("fit/Aa11Bb22.toml"),
        format!(
            "{}\n{}",
            fit_block("1.0.0", &sha_a1, &fits_a1, &no_a1),
            fit_block("2.0.0", &sha_a2, &fits_a2, &[("26.3-0.1.0", s1.as_str())])
        ),
    )
    .unwrap();
    fs::write(
        reg_dir.join("fit/Bb22Cc33.toml"),
        fit_block(
            "1.0.0",
            &sha_b1,
            &fits_a2[..3],
            &[
                ("26.3-0.1.0", s1.as_str()),
                ("nightly-26.3-2026-12-20-0c02067", s3.as_str()),
            ],
        ),
    )
    .unwrap();
    fs::write(
        reg_dir.join("fit/Cc33Dd44.toml"),
        fit_block("1.0.0", &sha_c1, &fits_a1, &no_a1),
    )
    .unwrap();

    let loaded = registry::load_generated(&checkout).expect("valid multi-line checkout");
    let downloads = index::Downloads::default();
    let (out_v3, out_v2) = (dir.path().join("out-v3"), dir.path().join("out-v2"));
    for (schema, out) in [(index::Schema::V3, &out_v3), (index::Schema::V2, &out_v2)] {
        index::write(
            &loaded,
            &checkout,
            100,
            "2026-12-20T00:00:00Z",
            &downloads,
            schema,
            out,
        )
        .unwrap();
    }

    let v3_bytes = fs::read(out_v3.join("index.json")).unwrap();
    let v2_bytes = fs::read(out_v2.join("index.json")).unwrap();
    parse_and_validate_catalog(&v3_bytes, SCHEMA_V3).expect("emitted v3 validates");
    parse_and_validate_catalog(&v2_bytes, SCHEMA_V2).expect("emitted v2 validates");

    let v3: Value = serde_json::from_slice(&v3_bytes).unwrap();
    let v2: Value = serde_json::from_slice(&v2_bytes).unwrap();

    assert_eq!(v3["schema"], 3);
    let v3_builds = v3["builds"].as_array().unwrap();
    assert_eq!(v3_builds.len(), 8);
    for build in v3_builds {
        let id = build["id"].as_str().unwrap();
        assert_eq!(build["game"].as_str(), build_game_line(id), "{id}");
    }
    assert_eq!(v3["projects"].as_array().unwrap().len(), 3);
    assert_eq!(v3["projects"][0]["releases"].as_array().unwrap().len(), 2);
    assert!(
        v3["projects"][0]["releases"][0]
            .get("dependency_unavailable")
            .is_none()
    );
    assert_eq!(v3["collections"].as_array().unwrap().len(), 3);
    assert_eq!(v3["revoked"].as_array().unwrap().len(), 2);
    for owner in [
        "Aa11Bb22", "Bb22Cc33", "Cc33Dd44", "ColKeep1", "ColDrop1", "ColDrop2",
    ] {
        assert!(
            out_v3.join("pages").join(owner).is_dir(),
            "v3 missing pages/{owner}"
        );
    }

    assert_eq!(v2["schema"], 2);
    let v2_builds = v2["builds"].as_array().unwrap();
    let v2_build_ids: Vec<&str> = v2_builds
        .iter()
        .map(|b| b["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        v2_build_ids,
        vec![
            "26.3-0.1.0",
            "nightly-2026-12-20-0c02067",
            "26.4-0.1.0",
            "26.4.1-0.1.0"
        ]
    );
    for build in v2_builds {
        assert!(
            build.get("game").is_none(),
            "v2 build must omit game: {build}"
        );
        assert!(is_valid_build_v2(build["id"].as_str().unwrap()));
    }

    let v2_projects = v2["projects"].as_array().unwrap();
    let v2_project_ids: Vec<&str> = v2_projects
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(v2_project_ids, vec!["Aa11Bb22", "Bb22Cc33"]);
    assert!(out_v2.join("pages/Aa11Bb22").is_dir() && out_v2.join("pages/Bb22Cc33").is_dir());
    assert!(!out_v2.join("pages/Cc33Dd44").exists());

    let alpha_releases = v2_projects[0]["releases"].as_array().unwrap();
    assert_eq!(alpha_releases.len(), 1);
    assert_eq!(alpha_releases[0]["version"], "1.0.0");
    assert_eq!(
        alpha_releases[0]["fits"],
        json!(["26.3-0.1.0", "nightly-2026-12-20-0c02067", "26.4-0.1.0"])
    );
    assert_eq!(alpha_releases[0]["does_not_fit"], json!(["26.4.1-0.1.0"]));
    assert_eq!(
        alpha_releases[0]["dependency_unavailable"],
        json!([
            { "build": "26.3-0.1.0", "mod": "gamma" },
            { "build": "nightly-2026-12-20-0c02067", "mod": "gamma" },
            { "build": "26.4-0.1.0", "mod": "gamma" }
        ])
    );

    let v2_collections = v2["collections"].as_array().unwrap();
    assert_eq!(v2_collections.len(), 1);
    assert_eq!(v2_collections[0]["id"], "ColKeep1");
    assert_eq!(v2_collections[0]["members"].as_array().unwrap().len(), 2);
    assert!(out_v2.join("pages/ColKeep1").is_dir());
    assert!(!out_v2.join("pages/ColDrop1").exists() && !out_v2.join("pages/ColDrop2").exists());

    assert_eq!(v2["revoked"], v3["revoked"]);
    assert_eq!(v2["revoked"].as_array().unwrap().len(), 2);

    for project in v2_projects {
        for release in project["releases"].as_array().unwrap() {
            assert!(is_valid_build_v2(release["sunrise"].as_str().unwrap()));
            for field in ["fits", "does_not_fit"] {
                for item in release
                    .get(field)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    assert!(is_valid_build_v2(item.as_str().unwrap()));
                }
            }
            for item in release
                .get("dependency_unavailable")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                assert!(is_valid_build_v2(item["build"].as_str().unwrap()));
            }
        }
    }
}
