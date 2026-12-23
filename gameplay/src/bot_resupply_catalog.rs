use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::Path,
    time::Duration,
};

const MAX_CATALOG_BYTES: u64 = 65_536;

/// Source identity, mode and qualified provider count for one retail map.
struct MapPins {
    map: &'static str,
    mode: i8,
    level_sha256: &'static str,
    clv_sha256: &'static str,
    qualification_sha256: &'static str,
    providers: usize,
}

/// Maps whose supply placements have a private qualification witness: the
/// three Sabotage maps (mode 0, visible, unfrozen, unsnapped placements) and
/// the Acquisition (mode 1) and Domination (mode 2) maps (every authored
/// placement under an identity parent). Catalogs for any other map, or for a
/// map in another mode, are rejected.
const QUALIFIED_MAPS: [MapPins; 9] = [
    MapPins {
        map: "mag_cosmodrome_final",
        mode: 0,
        level_sha256: "8157f5abc55ddd2ca9eaad3379e87ae909d0b8f7c9b08fa04f1f1e2d8018d96e",
        clv_sha256: "d336caea88351dda5f3204a34e64fdde8eabdf0532b3133e2338cdd150488f4b",
        qualification_sha256: "f24127b06399d1353e4bb1c1a73943278227cd31a1488eda409096099b089b0d",
        providers: 3,
    },
    MapPins {
        map: "mag_kennicott_final",
        mode: 0,
        level_sha256: "399a38f568f4cd4c9c1d787b8ebbe857506b807638dc19f7e2e893ef051332ec",
        clv_sha256: "f17814c8eea43f636541059c8eb910d3707ced53ff9d1cc87d0ad83300825b56",
        qualification_sha256: "39f2839c01b2251b84acac85b11cbcc0e66fae460afde11017abc03ff3840d06",
        providers: 2,
    },
    MapPins {
        map: "mag_remote_comms_final",
        mode: 0,
        level_sha256: "f066f00a74a58d36a531526f4216538300362d5f358a0f40c6b75f2edc226313",
        clv_sha256: "71f5dd11198a5d8d34055276a0fa031f8b8e833f2b8a6c6b9edb9fc4f3a1c888",
        qualification_sha256: "0198100a8c9bae0ae20b9df17a3cfa4b0ee4b3f689a00828abd47a1f744c3a1c",
        providers: 3,
    },
    MapPins {
        map: "mag_alaska_subpen_final",
        mode: 1,
        level_sha256: "fb0e9c12653dcecd9c6f444ec6c5a997aec7f99f481f7951065bf4b64a39f7a0",
        clv_sha256: "b4c2cfe7db94901b98c10a11f1d57a52cfed4941e061196627b3a753a3fe3a7e",
        qualification_sha256: "4b4aedc1ac7efea8ac319783ce52b61ba26c86950e953bdf7323765bcf366d6a",
        providers: 10,
    },
    MapPins {
        map: "mag_panama_military_base_final",
        mode: 1,
        level_sha256: "232e7abf68e89c669bcf6b3335830748975ce4216d3f5ed6b8b3317910e6b1f2",
        clv_sha256: "c054fe57e5fc8b81f2769368ac756cff36eafc8bf071cccc64ff912e330f1c6e",
        qualification_sha256: "9ab8eaf4351a2832534a79f20eca934bdde28276c94125dd579e50fa817b0a7b",
        providers: 9,
    },
    MapPins {
        map: "mag_voz_final",
        mode: 1,
        level_sha256: "e8bf8760097604ef7186583ef9f1208f5d8dc5fddc4f972f30990a79590cead4",
        clv_sha256: "19f7fc0bcf9877633776ca5b1ae4910404499f79315003f5f0671e536c355a65",
        qualification_sha256: "93fba73764fad8c88230d999f5646e1e877fa4a93cce442d94a70e8d3408fde9",
        providers: 11,
    },
    MapPins {
        map: "mag_baku_final",
        mode: 2,
        level_sha256: "e355622ac2b42c91d9aa22c0b46f80cbbc190dc61cc75c710157d08b4ba674e7",
        clv_sha256: "64add78c0f427360d58f82afa09eacf3abe743eb6bb5f57ae236a1c733f39e6f",
        qualification_sha256: "56b3915d59e7d05a31e8f375a48eb65db6aee97977dc60eeadad4f158bc63181",
        providers: 20,
    },
    MapPins {
        map: "mag_canal_final",
        mode: 2,
        level_sha256: "90295495a150c06762284b15de411fca11657557cb228fba8f854ee68ee6059e",
        clv_sha256: "7eff93236d9c5d2f56aadcb406cb7095ea9d69a18d96407e0801343ee859fdce",
        qualification_sha256: "8d85fa6ee3720c69f1dd5f9541bf248d2b5f9d0022ee18b6e04dbf928d757c5a",
        providers: 20,
    },
    MapPins {
        map: "mag_unalaska_final",
        mode: 2,
        level_sha256: "bbd2f66f3664aca428b04f879e9268df121b6d7fb4ca155f3e0b53a7a241b8ed",
        clv_sha256: "bdc4a33b6f3542ac84756f1bd22f6babc30f150aa07dbcc8ccf7e62a94aff0c3",
        qualification_sha256: "5214ed98dd87a769c2c9718630fe67ccbe8d2d54926f00c1fda7ca25264814fd",
        providers: 21,
    },
];

/// The same maps and selections on the clean 2.12 level overlays (the disc
/// archive with the 2.12 HDD patches applied). Each qualification is the
/// selection witness `tools/project-retail-bot-resupply.py --build v212`
/// reproduces from that level. 2.12 authors a twelfth VOZ placement. The
/// Escalation and Interdiction levels exist only in 2.12, as add-on archives.
const V212_QUALIFIED_MAPS: [MapPins; 15] = [
    MapPins {
        map: "mag_cosmodrome_final",
        mode: 0,
        level_sha256: "d49e5bd13f4d92735bb559711850a4600a43f4b97ea4df7447cd021f36d08b72",
        clv_sha256: "43be2c62bb3e6669a7c06bb3e2117b26d99f374ff6571fd6f0ceda4371d9ae4d",
        qualification_sha256: "5a14167fcb40d3359beefccfe893da507645179efd7de285e3a45ab07ed694dd",
        providers: 3,
    },
    MapPins {
        map: "mag_kennicott_final",
        mode: 0,
        level_sha256: "a2840b85384298d916b8011cc0f16ee501e5a936fd8dbd1a8047e8ec5ef70db7",
        clv_sha256: "d841c2705acce2d8da27e90ccb0c7097b4e03f88521579e734c8ab0a91eaf957",
        qualification_sha256: "76d639a69ef45e3ba8b44988ec625f63654599870e274bf88f3c6a7645853e47",
        providers: 2,
    },
    MapPins {
        map: "mag_remote_comms_final",
        mode: 0,
        level_sha256: "4581c2c874a62f96933489895d7d20b1dc404e7d4caad33e6b405e1ab04e83da",
        clv_sha256: "85b2bd689fc7cc33ccc43fa646c677f2b6633506fb924e04bfc6eeb3919736fa",
        qualification_sha256: "0fffe762671fd169ded9f70d01d87f6c960fec1fb153fb81231a113060b6c6a8",
        providers: 3,
    },
    MapPins {
        map: "mag_alaska_subpen_final",
        mode: 1,
        level_sha256: "266b774e9ac23a23b3aa80b75ea01a316851a33d5f1b1078d89310f416657ed6",
        clv_sha256: "38d67b1fcc27e96fcdf051dd727d8e05b53d0c7b2e99036674e2cf5c8a2fc310",
        qualification_sha256: "f51f34a698fa5bee10ca597ce18e1f4113de5454348ffd07d918f05885c12c34",
        providers: 10,
    },
    MapPins {
        map: "mag_panama_military_base_final",
        mode: 1,
        level_sha256: "a1309fe4460d24ce93ed58f7015b71ae6658364e4c6f205e3d7f7b7c69b80d0c",
        clv_sha256: "13cc5cfa6bd2eb335e44421125c00b7d05a7e43bdc60490b5d539f8f9260fb7f",
        qualification_sha256: "69cff2515a122948c224c985bc7df41c120b1f4b603e483517609ef336df4b82",
        providers: 9,
    },
    MapPins {
        map: "mag_voz_final",
        mode: 1,
        level_sha256: "4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e",
        clv_sha256: "7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88",
        qualification_sha256: "0338f69d4c4d03123ba50ee1ac021c409cf275200bde4a9576c91d70d9d07c6a",
        providers: 12,
    },
    MapPins {
        map: "mag_baku_final",
        mode: 2,
        level_sha256: "d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8",
        clv_sha256: "be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a",
        qualification_sha256: "bbd5f882560388fb1568875567c1c38ba4fd835c4fd73b30767b845c5e9b2408",
        providers: 20,
    },
    MapPins {
        map: "mag_canal_final",
        mode: 2,
        level_sha256: "29e2dce6365b51db54d12bc20a9de125faabf15b62f59f76bdb6853459ff0e8f",
        clv_sha256: "68bfd55f0c0bb51bc1d48f81422c7f546a9f4869e976be74b4cdc59cb93abec4",
        qualification_sha256: "6e588f736d6a7599f3a39f16daec39269fd4cdc688bf0c0e7c5dc0f97d447a0a",
        providers: 20,
    },
    MapPins {
        map: "mag_unalaska_final",
        mode: 2,
        level_sha256: "dcac9bfe7bf8039876ecf8c961c136a0d6bebf57550f010ada00c11159e1c74c",
        clv_sha256: "0744e8d0f7ae3eb2234ab907e6ae77e09ea06da65f2cd72924d41d9197b4ccbd",
        qualification_sha256: "032e80db3158bdea0599381b7b5cff609158adfb8b6c3b971f7729a18341d737",
        providers: 21,
    },
    MapPins {
        map: "mag_3fsabotage_valor_final",
        mode: crate::teams::ESCALATION_GAME_TYPE,
        level_sha256: "bb343069c200da1e6a53315f6291d92ac62942f740ddf9b50a2c379faec17c81",
        clv_sha256: "64858e3f430c2703253da3ec297f98f4ab018439f7ae72c75291c1be61064a84",
        qualification_sha256: "2c579d6f1cc6c6b5fa7d1179bbd8e8808728ec33c2b1ac0f80953fa593b0608a",
        providers: 3,
    },
    MapPins {
        map: "mag_3fsabotage_raven_final",
        mode: crate::teams::ESCALATION_GAME_TYPE,
        level_sha256: "37cc7bb20b834fe771788ebcd42bc9f90f34272a2e820d5a895b9e732405408c",
        clv_sha256: "bc4987efcc9d66caecd59fc23ad2cc58b0b11672a7add891c7f2fcbef615a298",
        qualification_sha256: "34d3148cd4988e748020cf809c0b52aa33f5c2ba95993e6131d676e2475c03c4",
        providers: 3,
    },
    MapPins {
        map: "mag_3f_sabotage_sver_final",
        mode: crate::teams::ESCALATION_GAME_TYPE,
        level_sha256: "9cf1d717dadb8f8162f0d4ff43c30ec7265fc165801507a2ee5a14fea8e96dda",
        clv_sha256: "32a5f06ee17ac137c3d64a48ad2714d784e305899920eec2b43342e4a46da350",
        qualification_sha256: "b048fbbb7feed272cb0722670dc424139c465b5739daa638d6d9bd99d0b06141",
        providers: 3,
    },
    MapPins {
        map: "mag_interdiction_raven_final",
        mode: crate::teams::INTERDICTION_GAME_TYPE,
        level_sha256: "4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e",
        clv_sha256: "bbb8149c4aa946f064c7f0c87adf6c5bfd8e3e72a647b53e41780e50e4b8f274",
        qualification_sha256: "40201e57654203a6add2900c520152e92c0e0da67b53be26277fe3e3180b8e23",
        providers: 5,
    },
    MapPins {
        map: "mag_interdiction_sver_final",
        mode: crate::teams::INTERDICTION_GAME_TYPE,
        level_sha256: "f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e",
        clv_sha256: "e3ff2fc6b205b0b2aeb884976ad84cf55fc0645439c7b945b357656884233449",
        qualification_sha256: "ef0fc8297f1fc1b3b45947cd866a443d715d76c581baa693a85e8ea5f23d192a",
        providers: 8,
    },
    MapPins {
        map: "mag_interdiction_valor_final",
        mode: crate::teams::INTERDICTION_GAME_TYPE,
        level_sha256: "c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382",
        clv_sha256: "31027677e990469beed28cd0e2d979aeb3cc2473cf30dcaf5968210df9b3b6d9",
        qualification_sha256: "1006ea89cf3adf693f1cb62737ed3e4ae3859382325f59647211c825ea7e26b5",
        providers: 9,
    },
];

/// The pins for one map's level archive, from either source set.
fn map_pins(map: &str, level_sha256: &str) -> Option<&'static MapPins> {
    QUALIFIED_MAPS
        .iter()
        .chain(V212_QUALIFIED_MAPS.iter())
        .find(|pins| pins.map == map && pins.level_sha256 == level_sha256)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderKey {
    pub source_offset: u32,
    pub name_token: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    archive_sha256: String,
    clv_sha256: String,
    qualification_sha256: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    source_offset: u32,
    name_token: u32,
    instance_sha256: String,
    definition_offset: u32,
    definition_token: u32,
    definition_sha256: String,
    center: [f64; 3],
    euler_xyz_degrees: [f64; 3],
    scales_xyz: [f64; 3],
    axes: [[f64; 3]; 3],
    tick_rate_seconds: f32,
    tolerance_m: f64,
}

impl Provider {
    fn key(&self) -> ProviderKey {
        ProviderKey {
            source_offset: self.source_offset,
            name_token: self.name_token,
        }
    }

    pub fn tick_rate_seconds(&self) -> f32 {
        self.tick_rate_seconds
    }

    pub fn contains(&self, anchor: [f64; 3]) -> bool {
        let offset: [f64; 3] = std::array::from_fn(|lane| anchor[lane] - self.center[lane]);
        self.axes.iter().zip(self.scales_xyz).all(|(axis, scale)| {
            let along_axis: f64 = axis.iter().zip(offset).map(|(a, b)| a * b).sum();
            along_axis.abs() <= scale * 0.5 + self.tolerance_m
        })
    }

    fn valid(&self) -> bool {
        self.source_offset > 0
            && self.name_token > 0
            && self.definition_offset > 0
            && self.definition_token > 0
            && is_digest(&self.instance_sha256)
            && is_digest(&self.definition_sha256)
            && self.tolerance_m.is_finite()
            && self.tolerance_m >= 0.0
            && self.center.iter().all(|value| value.is_finite())
            && self
                .scales_xyz
                .iter()
                .all(|value| value.is_finite() && *value > 0.0)
            && self.euler_xyz_degrees.iter().all(|value| value.is_finite())
            && Duration::try_from_secs_f32(self.tick_rate_seconds)
                .is_ok_and(|duration| !duration.is_zero())
            && self
                .axes
                .iter()
                .flatten()
                .zip(authored_axes(self.euler_xyz_degrees).iter().flatten())
                .all(|(axis, expected)| (axis - expected).abs() <= 1e-10)
    }
}

pub(crate) fn authored_axes(angles: [f64; 3]) -> [[f64; 3]; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = angles.map(|angle| angle.to_radians().sin_cos());
    [
        [cz * cy, sz * cy, -sy],
        [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
        [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx],
    ]
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(skip)]
    source_sha256: String,
    schema_version: u32,
    application_id: u32,
    map: String,
    mode: i8,
    spawn_sha256: String,
    collision_sha256: String,
    source: Source,
    providers: Vec<Provider>,
}

impl Catalog {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_CATALOG_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }

    #[cfg(test)]
    pub(crate) fn synthetic(anchor: [f64; 3], tick_rate_seconds: f32) -> Self {
        let pins = &QUALIFIED_MAPS[0];
        Self {
            source_sha256: "e".repeat(64),
            schema_version: 1,
            application_id: 20231,
            map: pins.map.into(),
            mode: 0,
            spawn_sha256: "c".repeat(64),
            collision_sha256: "d".repeat(64),
            source: Source {
                archive_sha256: pins.level_sha256.into(),
                clv_sha256: pins.clv_sha256.into(),
                qualification_sha256: pins.qualification_sha256.into(),
            },
            providers: vec![Provider {
                source_offset: 120,
                name_token: 9,
                instance_sha256: "a".repeat(64),
                definition_offset: 100,
                definition_token: 33,
                definition_sha256: "b".repeat(64),
                center: anchor,
                euler_xyz_degrees: [0.0; 3],
                scales_xyz: [2.0; 3],
                axes: authored_axes([0.0; 3]),
                tick_rate_seconds,
                tolerance_m: 1.0,
            }],
        }
    }

    fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_CATALOG_BYTES {
            return Err(io::Error::other("bot_resupply_catalog_too_large"));
        }
        let mut catalog: Self = serde_json::from_slice(bytes)?;
        catalog.source_sha256 = crate::navmesh::sha256(bytes);
        if !catalog.valid() {
            return Err(io::Error::other("bot_resupply_catalog_invalid"));
        }
        Ok(catalog)
    }

    fn valid(&self) -> bool {
        let Some(pins) = map_pins(&self.map, &self.source.archive_sha256) else {
            return false;
        };
        let mut names = BTreeSet::new();
        self.schema_version == 1
            && self.application_id == 20231
            && self.mode == pins.mode
            && is_digest(&self.spawn_sha256)
            && is_digest(&self.collision_sha256)
            && self.source.archive_sha256 == pins.level_sha256
            && self.source.clv_sha256 == pins.clv_sha256
            && self.source.qualification_sha256 == pins.qualification_sha256
            && self.providers.len() == pins.providers
            && self
                .providers
                .windows(2)
                .all(|rows| rows[0].source_offset < rows[1].source_offset)
            && self
                .providers
                .iter()
                .all(|provider| provider.valid() && names.insert(provider.name_token))
    }

    pub fn validate_binding(
        &self,
        application_id: u32,
        map: &str,
        mode: i8,
        spawn_sha: &str,
        collision_sha: &str,
    ) -> Result<(), &'static str> {
        if self.application_id != application_id
            || self.map != map
            || self.mode != mode
            || self.spawn_sha256 != spawn_sha
            || self.collision_sha256 != collision_sha
        {
            return Err("bot_resupply_catalog_binding_mismatch");
        }
        Ok(())
    }

    pub fn source_sha256(&self) -> &str {
        &self.source_sha256
    }

    pub fn map(&self) -> &str {
        &self.map
    }

    pub fn mode(&self) -> i8 {
        self.mode
    }

    pub fn keys(&self) -> impl Iterator<Item = ProviderKey> + '_ {
        self.providers.iter().map(Provider::key)
    }

    pub fn select(&self, anchor: [f64; 3]) -> Option<ProviderKey> {
        self.providers
            .iter()
            .find(|provider| provider.contains(anchor))
            .map(Provider::key)
    }

    pub fn provider(&self, key: ProviderKey) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.key() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const MAP: &str = "mag_cosmodrome_final";

    fn fixture() -> Value {
        fixture_for(&QUALIFIED_MAPS[0])
    }

    fn fixture_for(pins: &MapPins) -> Value {
        let profile = |source_offset, name_token| {
            json!({
                "source_offset": source_offset, "name_token": name_token,
                "instance_sha256": "a".repeat(64),
                "definition_offset": 100, "definition_token": 33, "definition_sha256": "b".repeat(64),
                "center": [4.0, 5.0, 6.0], "euler_xyz_degrees": [0.0, 90.0, 0.0],
                "scales_xyz": [6.0, 4.0, 2.0], "axes": [[0.0,0.0,-1.0], [0.0,1.0,0.0], [1.0,0.0,0.0]],
                "tick_rate_seconds": 2.5, "tolerance_m": 2.0,
            })
        };
        let providers: Vec<Value> = (0..pins.providers)
            .map(|index| profile(120 + 4 * index as u32, 9 + index as u32))
            .collect();
        json!({
            "schema_version": 1, "application_id": 20231, "map": pins.map, "mode": pins.mode,
            "spawn_sha256": "c".repeat(64), "collision_sha256": "d".repeat(64),
            "source": {"archive_sha256": pins.level_sha256, "clv_sha256": pins.clv_sha256,
                       "qualification_sha256": pins.qualification_sha256},
            "providers": providers,
        })
    }

    fn parses(raw: &Value) -> bool {
        Catalog::from_bytes(&serde_json::to_vec(raw).unwrap()).is_ok()
    }

    #[test]
    fn bot_resupply_catalog_accepts_each_qualified_map_with_its_own_pins() {
        assert_eq!(QUALIFIED_MAPS[0].map, MAP);
        assert_eq!(QUALIFIED_MAPS[0].providers, 3);
        let counts: Vec<_> = QUALIFIED_MAPS
            .iter()
            .map(|pins| (pins.map, pins.mode, pins.providers))
            .collect();
        assert_eq!(
            counts,
            [
                ("mag_cosmodrome_final", 0, 3),
                ("mag_kennicott_final", 0, 2),
                ("mag_remote_comms_final", 0, 3),
                ("mag_alaska_subpen_final", 1, 10),
                ("mag_panama_military_base_final", 1, 9),
                ("mag_voz_final", 1, 11),
                ("mag_baku_final", 2, 20),
                ("mag_canal_final", 2, 20),
                ("mag_unalaska_final", 2, 21),
            ]
        );
        let v212: Vec<_> = V212_QUALIFIED_MAPS
            .iter()
            .map(|pins| (pins.map, pins.mode, pins.providers))
            .collect();
        // The same maps and modes; 2.12 authors one more VOZ placement and
        // adds the three Escalation and the three Interdiction levels.
        let mode = crate::teams::INTERDICTION_GAME_TYPE;
        let expected: Vec<_> = counts
            .iter()
            .map(|&(map, mode, providers)| {
                (map, mode, providers + usize::from(map == "mag_voz_final"))
            })
            .chain([
                ("mag_3fsabotage_valor_final", 4, 3),
                ("mag_3fsabotage_raven_final", 4, 3),
                ("mag_3f_sabotage_sver_final", 4, 3),
                ("mag_interdiction_raven_final", mode, 5),
                ("mag_interdiction_sver_final", mode, 8),
                ("mag_interdiction_valor_final", mode, 9),
            ])
            .collect();
        assert_eq!(v212, expected);
        let all = || QUALIFIED_MAPS.iter().chain(V212_QUALIFIED_MAPS.iter());
        for pins in all() {
            let raw = fixture_for(pins);
            assert!(parses(&raw), "{}", pins.map);
            let catalog = Catalog::from_bytes(&serde_json::to_vec(&raw).unwrap()).unwrap();
            assert_eq!(catalog.keys().count(), pins.providers);
            assert_eq!((catalog.map(), catalog.mode()), (pins.map, pins.mode));
            let (spawn, collision) = ("c".repeat(64), "d".repeat(64));
            assert!(
                catalog
                    .validate_binding(20231, pins.map, pins.mode, &spawn, &collision)
                    .is_ok()
            );
            // A map is qualified in exactly one mode.
            for mode in (-1..=3).filter(|mode| *mode != pins.mode) {
                assert!(
                    catalog
                        .validate_binding(20231, pins.map, mode, &spawn, &collision)
                        .is_err()
                );
                let mut moved = raw.clone();
                moved["mode"] = json!(mode);
                assert!(!parses(&moved), "{} mode {mode}", pins.map);
            }
            // The other source set's identity or witness never completes this one.
            for other in all()
                .filter(|other| other.map == pins.map && other.level_sha256 != pins.level_sha256)
            {
                for (field, value) in [
                    ("clv_sha256", other.clv_sha256),
                    ("qualification_sha256", other.qualification_sha256),
                ] {
                    let mut mixed = raw.clone();
                    mixed["source"][field] = json!(value);
                    assert!(!parses(&mixed), "{} {field} across builds", pins.map);
                }
            }
            for other in all().filter(|other| other.map != pins.map) {
                assert!(
                    catalog
                        .validate_binding(20231, other.map, other.mode, &spawn, &collision)
                        .is_err()
                );
                // Another map's pins never qualify this map's name.
                let mut renamed = fixture_for(other);
                renamed["map"] = json!(pins.map);
                assert!(!parses(&renamed), "{} as {}", other.map, pins.map);
                // Another map's source identity or witness never qualifies this map.
                for (field, value) in [
                    ("archive_sha256", other.level_sha256),
                    ("clv_sha256", other.clv_sha256),
                    ("qualification_sha256", other.qualification_sha256),
                ] {
                    let mut mixed = raw.clone();
                    mixed["source"][field] = json!(value);
                    assert!(!parses(&mixed), "{} {field}", pins.map);
                }
            }
            // The provider count is exact per map.
            let mut fewer = raw.clone();
            fewer["providers"].as_array_mut().unwrap().pop();
            assert!(!parses(&fewer), "{}", pins.map);
            let mut more = raw.clone();
            let extra = json!({
                "source_offset": 900, "name_token": 99,
                "instance_sha256": "a".repeat(64),
                "definition_offset": 100, "definition_token": 33, "definition_sha256": "b".repeat(64),
                "center": [0.0, 0.0, 0.0], "euler_xyz_degrees": [0.0, 0.0, 0.0],
                "scales_xyz": [1.0, 1.0, 1.0], "axes": [[1.0,0.0,0.0], [0.0,1.0,0.0], [0.0,0.0,1.0]],
                "tick_rate_seconds": 1.0, "tolerance_m": 1.0,
            });
            more["providers"].as_array_mut().unwrap().push(extra);
            assert!(!parses(&more), "{}", pins.map);
        }
    }

    #[test]
    fn bot_resupply_catalog_rejects_unqualified_maps() {
        for map in ["mag_sabotage_unknown_final", "synthetic_map", ""] {
            let mut raw = fixture();
            raw["map"] = json!(map);
            assert!(!parses(&raw), "{map}");
        }
    }

    #[test]
    fn bot_resupply_catalog_binds_context_and_selects_inclusive_authored_box() {
        let catalog = Catalog::from_bytes(&serde_json::to_vec(&fixture()).unwrap()).unwrap();
        let spawn = "c".repeat(64);
        let collision = "d".repeat(64);
        assert!(
            catalog
                .validate_binding(20231, MAP, 0, &spawn, &collision)
                .is_ok()
        );
        for (application_id, map, mode, spawn_sha, collision_sha) in [
            (20230, MAP, 0, spawn.as_str(), collision.as_str()),
            (20231, "elsewhere", 0, spawn.as_str(), collision.as_str()),
            (20231, MAP, 1, spawn.as_str(), collision.as_str()),
            (20231, MAP, 0, "", collision.as_str()),
            (20231, MAP, 0, spawn.as_str(), ""),
        ] {
            assert!(
                catalog
                    .validate_binding(application_id, map, mode, spawn_sha, collision_sha)
                    .is_err()
            );
        }
        let key = catalog.select([7.0, 9.0, 1.0]).unwrap();
        assert_eq!(key.source_offset, 120);
        assert_eq!(key.name_token, 9);
        assert_eq!(catalog.provider(key).unwrap().tick_rate_seconds(), 2.5);
        assert!(catalog.select([7.001, 9.0, 1.0]).is_none());
        assert!(catalog.select([f64::NAN, 5.0, 6.0]).is_none());
    }

    #[test]
    fn bot_resupply_catalog_rejects_ambiguous_or_malformed_source() {
        for (field, value) in [
            ("name_token", json!(10)),
            ("source_offset", json!(124)),
            ("scales_xyz", json!([6, 0, 2])),
            ("axes", json!([[1, 0, 0], [0, 1, 0], [0, 0, 1]])),
            ("tick_rate_seconds", json!(0.0)),
            ("tolerance_m", json!(-1.0)),
            ("tolerance_m", Value::Null),
        ] {
            let mut raw = fixture();
            raw["providers"][0][field] = value;
            assert!(
                Catalog::from_bytes(&serde_json::to_vec(&raw).unwrap()).is_err(),
                "{field}"
            );
        }
        let mut raw = fixture();
        raw["source"]["clv_sha256"] = json!("f".repeat(64));
        assert!(Catalog::from_bytes(&serde_json::to_vec(&raw).unwrap()).is_err());
    }
}
