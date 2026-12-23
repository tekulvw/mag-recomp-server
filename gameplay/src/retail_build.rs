//! Pinned identities of the two retail builds whose data the worker accepts.
//!
//! The values mirror `tools/extraction/source_sets.py`. A catalog names one
//! build through its engine; every other identity it carries must then be that
//! same build's, so a v1.0 file can never complete a 2.12 identity set and the
//! reverse. Catalog-specific checks pick the build with [`by_engine`] and
//! compare each field to it.

use serde_json::Value;

/// The basis of an index our own server chose
/// (`tools/extraction/v212_vehicle_slots.py`): the 2.12 client accepts any free
/// index of its ground vehicle, helo and emplacement pools, so a 2.12 catalog
/// names this rule instead of a client observation, and a vehicle's role is
/// read from its source row, never from its index.
pub(crate) const SERVER_RULE: &str = "server_rule";

/// One retail build's pinned inputs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Build {
    /// The retail engine (`engine` role).
    pub engine: &'static str,
    /// Script resources: v1.0 `game.psarc`; 2.12 the disc game archive with
    /// the HDD scripts over it (`game_archive` role).
    pub game_archive: &'static str,
    /// Global resources: v1.0 `main.psarc`; 2.12 the disc main archive with
    /// the content patches over it (`main_archive` role).
    pub main_archive: &'static str,
    /// SHA-256 of the default `scripts/tokenoverride.zpr` member of the game
    /// archive.
    pub token_override: &'static str,
    /// (map, clean level archive, CLV) pinned for this build. v1.0 level
    /// archives are pinned by the catalogs that read them, not here.
    pub levels: &'static [(&'static str, &'static str, &'static str)],
}

pub(crate) const V1: Build = Build {
    engine: "0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c",
    game_archive: "b49c9435be729832029ad7019874d478080dc9764ebde1809b2851d353bc769f",
    main_archive: "a2e8345cd9f5c650ac22544096ba83e8c9e6f0fffd0ef69eb8791fb265f9baad",
    token_override: "2ef0ffb844d509ced081e1a181659b5c8b5b73c97ce766a8541e846ddff7e8bf",
    levels: &[],
};

pub(crate) const V212: Build = Build {
    engine: "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3",
    game_archive: "be9db71b4aef758f9838c7bc3d025e3d8ee72bfe4ce2e40ab8d49a4affd3ba40",
    main_archive: "89941203a8fbe8ac1f36631314b0a7ea9126a86ead3abbaf42de4e9b842019a2",
    token_override: "b06e79abe1ebc20d33108c6940f22cc587f11e0bddd68069dfdffb46c59493ed",
    levels: &V212_LEVELS,
};

/// The 2.12 clean level overlays and their CLVs (`level:*` roles and
/// `LEVEL_CLVS` of the `retail-v2.12` source set).
const V212_LEVELS: [(&str, &str, &str); 13] = [
    (
        "mag_cosmodrome_final",
        "d49e5bd13f4d92735bb559711850a4600a43f4b97ea4df7447cd021f36d08b72",
        "43be2c62bb3e6669a7c06bb3e2117b26d99f374ff6571fd6f0ceda4371d9ae4d",
    ),
    (
        "mag_kennicott_final",
        "a2840b85384298d916b8011cc0f16ee501e5a936fd8dbd1a8047e8ec5ef70db7",
        "d841c2705acce2d8da27e90ccb0c7097b4e03f88521579e734c8ab0a91eaf957",
    ),
    (
        "mag_remote_comms_final",
        "4581c2c874a62f96933489895d7d20b1dc404e7d4caad33e6b405e1ab04e83da",
        "85b2bd689fc7cc33ccc43fa646c677f2b6633506fb924e04bfc6eeb3919736fa",
    ),
    (
        "mag_alaska_subpen_final",
        "266b774e9ac23a23b3aa80b75ea01a316851a33d5f1b1078d89310f416657ed6",
        "38d67b1fcc27e96fcdf051dd727d8e05b53d0c7b2e99036674e2cf5c8a2fc310",
    ),
    (
        "mag_panama_military_base_final",
        "a1309fe4460d24ce93ed58f7015b71ae6658364e4c6f205e3d7f7b7c69b80d0c",
        "13cc5cfa6bd2eb335e44421125c00b7d05a7e43bdc60490b5d539f8f9260fb7f",
    ),
    (
        "mag_voz_final",
        "4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e",
        "7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88",
    ),
    (
        "mag_baku_final",
        "d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8",
        "be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a",
    ),
    (
        "mag_canal_final",
        "29e2dce6365b51db54d12bc20a9de125faabf15b62f59f76bdb6853459ff0e8f",
        "68bfd55f0c0bb51bc1d48f81422c7f546a9f4869e976be74b4cdc59cb93abec4",
    ),
    (
        "mag_unalaska_final",
        "dcac9bfe7bf8039876ecf8c961c136a0d6bebf57550f010ada00c11159e1c74c",
        "0744e8d0f7ae3eb2234ab907e6ae77e09ea06da65f2cd72924d41d9197b4ccbd",
    ),
    (
        "mag_3fsabotage_valor_final",
        "bb343069c200da1e6a53315f6291d92ac62942f740ddf9b50a2c379faec17c81",
        "64858e3f430c2703253da3ec297f98f4ab018439f7ae72c75291c1be61064a84",
    ),
    (
        "mag_interdiction_raven_final",
        "4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e",
        "bbb8149c4aa946f064c7f0c87adf6c5bfd8e3e72a647b53e41780e50e4b8f274",
    ),
    (
        "mag_interdiction_valor_final",
        "c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382",
        "31027677e990469beed28cd0e2d979aeb3cc2473cf30dcaf5968210df9b3b6d9",
    ),
    (
        "mag_interdiction_sver_final",
        "f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e",
        "e3ff2fc6b205b0b2aeb884976ad84cf55fc0645439c7b945b357656884233449",
    ),
];

/// Source-set name 2.12 combat metadata records (`project-retail-combat.py`).
pub(crate) const V212_SOURCE_SET: &str = "retail-v2.12";

/// The build whose engine this is, if it is one of the two pinned engines.
pub(crate) fn by_engine(engine: &str) -> Option<&'static Build> {
    [&V1, &V212]
        .into_iter()
        .find(|build| build.engine == engine)
}

impl Build {
    pub(crate) fn is_v212(&self) -> bool {
        self.engine == V212.engine
    }

    /// Whether `archive` and `clv` are this build's pinned level for `map`.
    pub(crate) fn names_level(&self, map: &str, archive: &str, clv: &str) -> bool {
        self.levels
            .iter()
            .any(|&(name, level, level_clv)| name == map && level == archive && level_clv == clv)
    }

    /// A source-qualified weapon catalog's item inputs agree with the loaded
    /// combat metadata of this build. v1.0 metadata records the native binding
    /// report and the bootstrap it was checked with; 2.12 metadata binds wire
    /// IDs to the 2.12 Armory (`armory_sha256`, which takes the binding
    /// report's place) and records no bootstrap, so a 2.12 bootstrap digest is
    /// checked for syntax only.
    pub(crate) fn combat_binds(
        &self,
        provenance: &Value,
        archive: &str,
        items: &str,
        bindings: &str,
        bootstrap: &str,
    ) -> bool {
        let named =
            |key: &str, value: &str| digest(value) && provenance[key].as_str() == Some(value);
        if self.is_v212() {
            provenance["source_set"].as_str() == Some(V212_SOURCE_SET)
                && named("engine_sha256", self.engine)
                && named("source_archive_sha256", archive)
                && named("catalog_sha256", items)
                && named("armory_sha256", bindings)
                && digest(bootstrap)
        } else {
            named("original_retail_elf_sha256", self.engine)
                && named("source_archive_sha256", archive)
                && named("catalog_sha256", items)
                && named("binding_report_sha256", bindings)
                && named("bootstrap_sha256", bootstrap)
        }
    }
}

/// A lower-case SHA-256 hex digest.
pub(crate) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_engine_names_one_build_and_no_identity_is_shared() {
        assert_eq!(by_engine(V1.engine), Some(&V1));
        assert_eq!(by_engine(V212.engine), Some(&V212));
        assert_eq!(by_engine(&"0".repeat(64)), None);
        for (old, new) in [
            (V1.engine, V212.engine),
            (V1.game_archive, V212.game_archive),
            (V1.main_archive, V212.main_archive),
            (V1.token_override, V212.token_override),
        ] {
            assert_ne!(old, new);
            assert!(digest(old) && digest(new));
        }
        assert!(V212.is_v212() && !V1.is_v212());
        assert!(V212.names_level("mag_canal_final", V212_LEVELS[7].1, V212_LEVELS[7].2));
        assert!(!V212.names_level("mag_baku_final", V212_LEVELS[7].1, V212_LEVELS[7].2));
        assert!(!V1.names_level(V212_LEVELS[0].0, V212_LEVELS[0].1, V212_LEVELS[0].2));
    }

    #[test]
    fn combat_bindings_follow_each_build_s_provenance_keys() {
        let (archive, items, bindings, bootstrap) = (
            "a".repeat(64),
            "b".repeat(64),
            "c".repeat(64),
            "d".repeat(64),
        );
        let v1 = json!({"original_retail_elf_sha256":V1.engine,"source_archive_sha256":archive,
            "catalog_sha256":items,"binding_report_sha256":bindings,"bootstrap_sha256":bootstrap});
        assert!(V1.combat_binds(&v1, &archive, &items, &bindings, &bootstrap));
        assert!(!V212.combat_binds(&v1, &archive, &items, &bindings, &bootstrap));
        let v212 = json!({"source_set":"retail-v2.12","engine_sha256":V212.engine,
            "source_archive_sha256":archive,"catalog_sha256":items,"armory_sha256":bindings});
        assert!(V212.combat_binds(&v212, &archive, &items, &bindings, &bootstrap));
        assert!(!V1.combat_binds(&v212, &archive, &items, &bindings, &bootstrap));
        for key in [
            "source_set",
            "engine_sha256",
            "armory_sha256",
            "catalog_sha256",
        ] {
            let mut moved = v212.clone();
            moved[key] = json!("e".repeat(64));
            assert!(
                !V212.combat_binds(&moved, &archive, &items, &bindings, &bootstrap),
                "{key}"
            );
        }
        assert!(!V212.combat_binds(&v212, &archive, &items, &bindings, "D"));
    }
}
