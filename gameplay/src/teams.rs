//! A match's team count and values kept per team.
//!
//! Every existing world has two teams. Escalation has three; its match profile
//! names each team's faction, in the map's order. [`PerTeam`] holds one value per active team and serialises
//! exactly that many, so a two-team value writes the same JSON as the
//! `[T; 2]` it replaces. See `docs/three-team-design.md`.
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{Error as _, SeqAccess, Visitor},
};
use std::{
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    ops::{Index, IndexMut},
};

/// The most teams any match has.
pub const MAX_TEAMS: usize = 3;
/// Internal Domination mode.
pub const DOMINATION_GAME_TYPE: i8 = 2;
/// Internal game type of 2.12 Escalation, the only mode with three teams.
/// v1.0 has no such mode; 4 is the next unused v1.0 game type, mapped to the
/// 2.12 value at the 2.12 boundaries.
pub const ESCALATION_GAME_TYPE: i8 = 4;
/// Internal Interdiction mode; mapped to native 2.12 game type 3 at the boundary.
pub const INTERDICTION_GAME_TYPE: i8 = 5;
/// Modes whose launcher rockets and frags use the static collision world:
/// Sabotage, Escalation and Interdiction load no represented projectile scene.
pub const fn static_world_weapons(game_type: i8) -> bool {
    matches!(game_type, 0 | ESCALATION_GAME_TYPE | INTERDICTION_GAME_TYPE)
}
/// Advertised by a worker whose registry has a three-faction profile row.
pub const THREE_FACTION_PROFILES_CAPABILITY: &str = "three_faction_profiles_v1";

/// How many teams a match has: 2 or 3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TeamCount(Count);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Count {
    #[default]
    Two,
    Three,
}
impl TeamCount {
    pub const TWO: Self = Self(Count::Two);
    pub const THREE: Self = Self(Count::Three);
    pub const fn get(self) -> u8 {
        match self.0 {
            Count::Two => 2,
            Count::Three => 3,
        }
    }
    pub const fn len(self) -> usize {
        self.get() as usize
    }
    /// Never true: a match has at least two teams.
    pub const fn is_empty(self) -> bool {
        false
    }
    /// Whether `team` is one of this match's teams.
    pub const fn contains(self, team: u8) -> bool {
        team < self.get()
    }
    /// This match's team numbers, in order.
    pub fn teams(self) -> std::ops::Range<u8> {
        0..self.get()
    }
}
impl TryFrom<u8> for TeamCount {
    type Error = &'static str;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            2 => Ok(Self::TWO),
            3 => Ok(Self::THREE),
            _ => Err("invalid_team_count"),
        }
    }
}
impl TryFrom<usize> for TeamCount {
    type Error = &'static str;
    fn try_from(value: usize) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .map_err(|_| "invalid_team_count")
            .and_then(Self::try_from)
    }
}
impl From<TeamCount> for u8 {
    fn from(value: TeamCount) -> Self {
        value.get()
    }
}
impl From<TeamCount> for usize {
    fn from(value: TeamCount) -> Self {
        value.len()
    }
}
impl PartialEq<u8> for TeamCount {
    fn eq(&self, other: &u8) -> bool {
        self.get() == *other
    }
}
impl fmt::Display for TeamCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}
impl Serialize for TeamCount {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.get())
    }
}
impl<'de> Deserialize<'de> for TeamCount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(u8::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

/// One value per active team.
///
/// Indexing, iteration, equality, hashing and serde all see only the active
/// teams; the unused slot of a two-team value is never observable. Indexing a
/// team at or above the count panics, as indexing `[T; 2]` with 2 did.
#[derive(Clone, Copy)]
pub struct PerTeam<T> {
    values: [T; MAX_TEAMS],
    count: TeamCount,
}
impl<T: Clone> PerTeam<T> {
    /// `value` for every team.
    pub fn filled(count: TeamCount, value: T) -> Self {
        Self {
            values: [value.clone(), value.clone(), value],
            count,
        }
    }
    /// `f(team)` for every team, in team order; `f` never sees an inactive team.
    pub fn from_fn(count: TeamCount, mut f: impl FnMut(u8) -> T) -> Self {
        let first = f(0);
        let second = f(1);
        let third = if count == TeamCount::THREE {
            f(2)
        } else {
            second.clone()
        };
        Self {
            values: [first, second, third],
            count,
        }
    }
    /// A slice of two or three values; any other length is refused.
    pub fn try_from_slice(values: &[T]) -> Result<Self, &'static str> {
        let count = TeamCount::try_from(values.len())?;
        Ok(Self::from_fn(count, |team| {
            values[usize::from(team)].clone()
        }))
    }
    /// The two-team value, for code that only ever handles two teams (the
    /// v1.0 wire, Sabotage, Domination and Acquisition). A three-team value is
    /// refused rather than truncated.
    pub fn two_teams(&self) -> Result<[T; 2], &'static str> {
        if self.count == TeamCount::TWO {
            Ok([self.values[0].clone(), self.values[1].clone()])
        } else {
            Err("three_teams_unsupported")
        }
    }
    pub fn map<U: Clone>(&self, mut f: impl FnMut(&T) -> U) -> PerTeam<U> {
        PerTeam::from_fn(self.count, |team| f(&self.values[usize::from(team)]))
    }
}
impl<T> PerTeam<T> {
    pub fn team_count(&self) -> TeamCount {
        self.count
    }
    pub fn len(&self) -> usize {
        self.count.len()
    }
    /// Never true: a match has at least two teams.
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn as_slice(&self) -> &[T] {
        &self.values[..self.count.len()]
    }
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        let count = self.count.len();
        &mut self.values[..count]
    }
    /// `team`'s value; `None` for a team this match does not have.
    pub fn get(&self, team: u8) -> Option<&T> {
        self.as_slice().get(usize::from(team))
    }
    pub fn get_mut(&mut self, team: u8) -> Option<&mut T> {
        self.as_mut_slice().get_mut(usize::from(team))
    }
    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.as_slice().iter()
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.as_mut_slice().iter_mut()
    }
    /// Every team with its value, in team order.
    pub fn teams(&self) -> impl Iterator<Item = (u8, &T)> {
        self.iter()
            .enumerate()
            .map(|(team, value)| (team as u8, value))
    }
    /// Every team except `team` with its value: `team`'s enemies.
    pub fn others(&self, team: u8) -> impl Iterator<Item = (u8, &T)> {
        self.teams().filter(move |(other, _)| *other != team)
    }
    pub fn contains(&self, value: &T) -> bool
    where
        T: PartialEq,
    {
        self.as_slice().contains(value)
    }
}
impl<T: Clone> From<[T; 2]> for PerTeam<T> {
    fn from([first, second]: [T; 2]) -> Self {
        Self {
            values: [first, second.clone(), second],
            count: TeamCount::TWO,
        }
    }
}
impl<T> From<[T; 3]> for PerTeam<T> {
    fn from(values: [T; 3]) -> Self {
        Self {
            values,
            count: TeamCount::THREE,
        }
    }
}
impl<T: Default + Clone> Default for PerTeam<T> {
    /// Two teams of `T::default()`: the value every two-team default had.
    fn default() -> Self {
        Self::filled(TeamCount::TWO, T::default())
    }
}
impl<T> Index<usize> for PerTeam<T> {
    type Output = T;
    fn index(&self, team: usize) -> &T {
        &self.as_slice()[team]
    }
}
impl<T> IndexMut<usize> for PerTeam<T> {
    fn index_mut(&mut self, team: usize) -> &mut T {
        &mut self.as_mut_slice()[team]
    }
}
impl<T: PartialEq> PartialEq for PerTeam<T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl<T: Eq> Eq for PerTeam<T> {}
impl<T: PartialEq, const N: usize> PartialEq<[T; N]> for PerTeam<T> {
    fn eq(&self, other: &[T; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl<T: PartialEq, const N: usize> PartialEq<PerTeam<T>> for [T; N] {
    fn eq(&self, other: &PerTeam<T>) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl<T: Hash> Hash for PerTeam<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}
impl<T: fmt::Debug> fmt::Debug for PerTeam<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}
impl<'a, T> IntoIterator for &'a PerTeam<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<T> IntoIterator for PerTeam<T> {
    type Item = T;
    type IntoIter = std::iter::Take<std::array::IntoIter<T, MAX_TEAMS>>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.into_iter().take(self.count.len())
    }
}
impl<T: Serialize> Serialize for PerTeam<T> {
    /// Exactly the active teams, as a JSON array.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}
impl<'de, T: Deserialize<'de> + Clone> Deserialize<'de> for PerTeam<T> {
    /// A two- or three-element array; its length is the team count.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Values<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de> + Clone> Visitor<'de> for Values<T> {
            type Value = PerTeam<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an array of one value per team (2 or 3)")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut values = Vec::with_capacity(MAX_TEAMS);
                while let Some(value) = seq.next_element()? {
                    if values.len() == MAX_TEAMS {
                        return Err(A::Error::invalid_length(MAX_TEAMS + 1, &self));
                    }
                    values.push(value);
                }
                PerTeam::try_from_slice(&values)
                    .map_err(|_| A::Error::invalid_length(values.len(), &self))
            }
        }
        deserializer.deserialize_seq(Values(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn team_counts_are_two_or_three() {
        assert_eq!(TeamCount::default(), TeamCount::TWO);
        assert_eq!(TeamCount::try_from(2_u8), Ok(TeamCount::TWO));
        assert_eq!(TeamCount::try_from(3_u8), Ok(TeamCount::THREE));
        for refused in [0_u8, 1, 4, 255] {
            assert_eq!(TeamCount::try_from(refused), Err("invalid_team_count"));
        }
        assert_eq!(TeamCount::try_from(300_usize), Err("invalid_team_count"));
        assert!(TeamCount::TWO.contains(1) && !TeamCount::TWO.contains(2));
        assert!(TeamCount::THREE.contains(2) && !TeamCount::THREE.contains(3));
        assert_eq!(TeamCount::THREE.teams().collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(serde_json::to_string(&TeamCount::THREE).unwrap(), "3");
        assert!(serde_json::from_str::<TeamCount>("4").is_err());
    }

    #[test]
    fn two_team_json_is_identical_to_the_array_it_replaces() {
        let cases: [[i16; 2]; 4] = [[0, 0], [1200, 1000], [-1, 7], [i16::MIN, i16::MAX]];
        for array in cases {
            let teams = PerTeam::from(array);
            assert_eq!(
                serde_json::to_string(&teams).unwrap(),
                serde_json::to_string(&array).unwrap()
            );
            assert_eq!(
                serde_json::to_vec_pretty(&teams).unwrap(),
                serde_json::to_vec_pretty(&array).unwrap()
            );
            assert_eq!(serde_json::to_value(teams).unwrap(), json!(array));
            // Inside a record built with json!, as every bridge line is.
            assert_eq!(
                json!({"op":"x","minimum_players_per_team":PerTeam::from([1_usize, 0])})
                    .to_string(),
                json!({"op":"x","minimum_players_per_team":[1_usize, 0]}).to_string()
            );
            let back: PerTeam<i16> =
                serde_json::from_str(&serde_json::to_string(&array).unwrap()).unwrap();
            assert_eq!(back, teams);
            assert_eq!(back.team_count(), TeamCount::TWO);
        }
        let options = PerTeam::from([None, Some(3_u32)]);
        assert_eq!(serde_json::to_string(&options).unwrap(), "[null,3]");
        let scores: Option<PerTeam<i16>> = Some([5, 6].into());
        assert_eq!(serde_json::to_string(&scores).unwrap(), "[5,6]");
    }

    #[test]
    fn three_teams_round_trip_and_bad_lengths_are_refused() {
        let teams = PerTeam::from([800_i16, 785, 800]);
        assert_eq!(serde_json::to_string(&teams).unwrap(), "[800,785,800]");
        let back: PerTeam<i16> = serde_json::from_str("[800,785,800]").unwrap();
        assert_eq!(back, teams);
        assert_eq!(back.team_count(), TeamCount::THREE);
        for refused in ["[]", "[1]", "[1,2,3,4]", "[1,2,3,4,5]", "{}", "7"] {
            assert!(
                serde_json::from_str::<PerTeam<i16>>(refused).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn only_active_teams_are_visible() {
        let mut two = PerTeam::from([1_u32, 2]);
        assert_eq!(two.len(), 2);
        assert_eq!(two.get(2), None);
        assert_eq!(two.get_mut(2), None);
        assert_eq!(two.iter().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(two.into_iter().collect::<Vec<_>>(), [1, 2]);
        assert!(!two.contains(&3));
        two[1] = 9;
        assert_eq!(two, [1, 9]);
        assert_eq!([1, 9], two);
        assert_ne!(two, [1, 9, 9]);
        // The unused slot never affects equality or hashing.
        let a = PerTeam::from_fn(TeamCount::TWO, u32::from);
        let mut b = PerTeam::from([0_u32, 1]);
        b.values[2] = 77;
        assert_eq!(a, b);
        let hash = |value: &PerTeam<u32>| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            value.hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&a), hash(&b));
        assert_eq!(format!("{b:?}"), "[0, 1]");
        assert_eq!(PerTeam::<usize>::default(), [0, 0]);
        assert_eq!(
            PerTeam::filled(TeamCount::THREE, 4_u8),
            PerTeam::from([4, 4, 4])
        );
    }

    #[test]
    #[should_panic]
    fn indexing_a_missing_team_panics_like_the_array_did() {
        let two = PerTeam::from([1_u8, 2]);
        let _ = two[2];
    }

    #[test]
    fn enemies_are_every_other_team() {
        let three = PerTeam::from(['a', 'b', 'c']);
        assert_eq!(three.others(1).collect::<Vec<_>>(), [(0, &'a'), (2, &'c')]);
        let two = PerTeam::from(['a', 'b']);
        assert_eq!(two.others(0).collect::<Vec<_>>(), [(1, &'b')]);
        assert_eq!(
            three.teams().map(|(team, _)| team).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn from_fn_never_asks_for_an_inactive_team() {
        let mut asked = Vec::new();
        let two = PerTeam::from_fn(TeamCount::TWO, |team| {
            asked.push(team);
            team
        });
        assert_eq!(asked, [0, 1]);
        assert_eq!(two, [0, 1]);
        assert_eq!(two.map(|v| v * 2), [0, 2]);
        assert_eq!(two.two_teams(), Ok([0, 1]));
        assert_eq!(
            PerTeam::from([0, 1, 2]).two_teams(),
            Err("three_teams_unsupported")
        );
        assert_eq!(PerTeam::try_from_slice(&[1, 2, 3]).unwrap(), [1, 2, 3]);
        assert!(PerTeam::try_from_slice(&[1]).is_err());
    }

    use crate::{match_flow::OutcomeRule, replication::SquadAddress, spawn_catalog::SpawnCatalog};
    use serde_json::Value;

    #[test]
    fn a_third_team_has_squads_32_to_47_only_when_the_match_has_it() {
        assert_eq!(SquadAddress::from_index(32), Err("invalid_squad_index"));
        assert_eq!(
            SquadAddress::from_index_for_teams(TeamCount::TWO, 32),
            Err("invalid_squad_index")
        );
        let squad = SquadAddress::from_index_for_teams(TeamCount::THREE, 35).unwrap();
        assert_eq!(
            (squad.team(), squad.platoon_index(), squad.squad_index()),
            (2, 8, 35)
        );
        assert_eq!(
            SquadAddress::from_index_for_teams(TeamCount::THREE, 48),
            Err("invalid_squad_index")
        );
        assert!(SquadAddress::new(2, 0, 0).is_err());
        assert!(SquadAddress::new_for_teams(TeamCount::TWO, 2, 0, 0).is_err());
        for index in 0..32 {
            assert_eq!(
                SquadAddress::from_index(index),
                SquadAddress::from_index_for_teams(TeamCount::TWO, index)
            );
        }
    }

    fn catalog(profile: Value, squads: &[(u8, Option<u8>)]) -> Value {
        let squads: Vec<_> = squads
            .iter()
            .map(|(team, faction)| {
                json!({"index":u16::from(*team) * 16,"team":team,"platoon":0,"squad":0,
                    "faction":faction,"available":[0],"default_spawn":0})
            })
            .collect();
        json!({
            "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC teams",
            "active":{"map_name":"synthetic","squad_index":0,"default_spawn":0,"available":[0]},
            "match_profile":profile,
            "maps":[{"name":"synthetic","owner_faction":1,"spawn_count":1,
                "locations":[{"index":0,"token":7,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
                "squads":squads}]
        })
    }
    fn load(value: &Value) -> Result<SpawnCatalog, String> {
        SpawnCatalog::from_json(&value.to_string()).map_err(|error| error.to_string())
    }
    fn escalation_profile() -> Value {
        json!({"game_type":4,"auto_assign_teams":true,"team_capacity":1,"squad_capacity":1,
            "factions":[2,1,0],"spawn_wave_ms":[20000,20000,20000],"maximum_points":[800,800,800],
            "has_bunkers":false,"has_objectives":false})
    }
    const THREE_SQUADS: [(u8, Option<u8>); 3] = [(0, Some(2)), (1, None), (2, Some(0))];

    #[test]
    fn interdiction_catalog_requires_two_teams_and_unknown_modes_stay_refused() {
        let profile = json!({"game_type":5,"auto_assign_teams":true,"team_capacity":1,
            "squad_capacity":1,"attacking_faction":0,"has_bunkers":false,"has_objectives":false});
        let two = load(&catalog(profile.clone(), &[(0, None), (1, Some(1))]))
            .unwrap()
            .match_profile();
        assert_eq!(two.game_type, 5);
        assert_eq!(two.team_count, TeamCount::TWO);
        assert_eq!(two.factions.len(), 2);
        let mut unknown = profile;
        unknown["game_type"] = json!(6);
        assert_eq!(
            load(&catalog(unknown, &[(0, None), (1, Some(1))]))
                .err()
                .as_deref(),
            Some("invalid_match_profile")
        );
        let mut three = escalation_profile();
        three["game_type"] = json!(5);
        assert_eq!(
            load(&catalog(three, &THREE_SQUADS)).err().as_deref(),
            Some("invalid_three_faction_profile")
        );
    }

    #[test]
    fn three_faction_catalogs_map_team_slots_to_their_listed_factions() {
        let policy = load(&catalog(escalation_profile(), &THREE_SQUADS))
            .unwrap()
            .match_profile();
        assert_eq!(policy.team_count, TeamCount::THREE);
        assert_eq!(policy.factions, [2, 1, 0]);
        assert_eq!((policy.attacking_faction, policy.defending_faction), (2, 1));
        assert_eq!(policy.faction_of(2), Some(0));
        assert_eq!(policy.teams_of(0).collect::<Vec<_>>(), [2]);
        // The map's home faction is the map's, whichever slot it plays.
        assert_eq!(policy.owner_faction, 1);
        // The initial delays default to the waves, per team.
        assert_eq!(policy.initial_spawn_delay_ms, [20000, 20000, 20000]);
        // The CLI override names two teams; a three-team catalog refuses it.
        assert_eq!(
            load(&catalog(escalation_profile(), &THREE_SQUADS))
                .unwrap()
                .with_initial_spawn_delay_ms([1000, 1000])
                .err(),
            Some("match_profile_team_count_mismatch")
        );
    }

    #[test]
    fn three_faction_catalogs_are_refused_unless_well_formed() {
        let refuse = |edit: &dyn Fn(&mut Value), squads: &[(u8, Option<u8>)], code: &str| {
            let mut profile = escalation_profile();
            edit(&mut profile);
            assert_eq!(
                load(&catalog(profile, squads)).err().as_deref(),
                Some(code),
                "{code}"
            );
        };
        let three = &THREE_SQUADS;
        refuse(
            &|p| p["game_type"] = json!(2),
            three,
            "invalid_three_faction_profile",
        );
        refuse(
            &|p| p["attacking_faction"] = json!(0),
            three,
            "invalid_three_faction_profile",
        );
        refuse(
            &|p| p["factions"] = json!([0, 0, 1]),
            three,
            "invalid_three_faction_profile",
        );
        refuse(
            &|p| p["factions"] = json!([0, 1, 3]),
            three,
            "invalid_three_faction_profile",
        );
        refuse(
            &|p| p["factions"] = json!([0, 1]),
            three,
            "invalid_three_faction_profile",
        );
        refuse(
            &|p| {
                p.as_object_mut().unwrap().remove("maximum_points");
            },
            three,
            "invalid_three_faction_profile",
        );
        refuse(
            &|p| p["spawn_wave_ms"] = json!([1, 1]),
            three,
            "match_profile_team_count_mismatch",
        );
        refuse(
            &|p| p["initial_spawn_delay_ms"] = json!([1, 1]),
            three,
            "match_profile_team_count_mismatch",
        );
        // A squad naming another team's faction.
        refuse(
            &|_| {},
            &[(0, Some(2)), (1, None), (2, Some(1))],
            "invalid_squad_spawn_binding",
        );
        // Two-team catalogs never take a third team's squads or lists.
        let two = json!({"game_type":0,"auto_assign_teams":true,"team_capacity":1,
            "squad_capacity":1,"attacking_faction":0,"has_bunkers":false,"has_objectives":false});
        assert!(load(&catalog(two.clone(), &[(0, None), (1, Some(1))])).is_ok());
        assert_eq!(
            load(&catalog(two.clone(), &[(0, None), (1, Some(1)), (2, None)]))
                .err()
                .as_deref(),
            Some("invalid_squad_address")
        );
        // Game type 4 is Escalation, which always has three teams: a
        // two-team catalog of that type is refused, not served on two.
        let mut two_team_escalation = two.clone();
        two_team_escalation["game_type"] = json!(4);
        assert_eq!(
            load(&catalog(two_team_escalation, &[(0, None), (1, Some(1))]))
                .err()
                .as_deref(),
            Some("invalid_three_faction_profile")
        );
        let mut three_points = two;
        three_points["maximum_points"] = json!([1, 1, 1]);
        assert_eq!(
            load(&catalog(three_points, &[(0, None), (1, Some(1))]))
                .err()
                .as_deref(),
            Some("match_profile_team_count_mismatch")
        );
    }

    #[test]
    fn two_team_outcomes_keep_their_rule_and_escalation_is_first_to_zero() {
        let max = PerTeam::from([1200_i16, 1000]);
        let two = OutcomeRule::for_game_type(0);
        assert_eq!(two, OutcomeRule::TwoTeam);
        for game_type in [0, 1, 2, 3] {
            assert_eq!(OutcomeRule::for_game_type(game_type), OutcomeRule::TwoTeam);
        }
        assert_eq!(two.decide(&[5, 5].into(), &max, 50), None);
        // Team 0 at 0 makes team 1 the winner; otherwise team 0 wins.
        assert_eq!(two.decide(&[0, 600].into(), &max, 50), Some((1, true)));
        assert_eq!(two.decide(&[0, 400].into(), &max, 50), Some((1, false)));
        assert_eq!(two.decide(&[700, 0].into(), &max, 50), Some((0, true)));
        assert_eq!(two.decide(&[0, 0].into(), &max, 50), Some((1, false)));
        assert_eq!(two.terminal_reason(0), "attacker_victory");
        assert_eq!(two.terminal_reason(1), "defender_victory");

        let escalation = OutcomeRule::for_game_type(ESCALATION_GAME_TYPE);
        assert_eq!(escalation, OutcomeRule::FirstToZero);
        let max = PerTeam::from([800_i16, 800, 800]);
        assert_eq!(escalation.decide(&[15, 800, 400].into(), &max, 50), None);
        // The first team at 0 wins; major when every loser keeps half.
        assert_eq!(
            escalation.decide(&[400, 0, 450].into(), &max, 50),
            Some((1, true))
        );
        assert_eq!(
            escalation.decide(&[399, 0, 800].into(), &max, 50),
            Some((1, false))
        );
        // Several at 0 on one tick: the lowest team index.
        assert_eq!(
            escalation.decide(&[800, 0, 0].into(), &max, 50),
            Some((1, false))
        );
        assert_eq!(escalation.terminal_reason(2), "team_2_victory");
    }
}
