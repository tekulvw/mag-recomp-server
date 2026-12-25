//! `--development-hospital-health`: a test-world lever that starts hospitals
//! below full health, so a few low-damage hits walk one through its damage
//! stages to destruction. Repair still restores the profile's full health.
//! Without the flag nothing changes.
use std::collections::BTreeMap;

/// Starting health in wire quarter points, for every hospital or by
/// hospital (engine emplacement) index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    all: Option<u16>,
    by_index: BTreeMap<u16, u16>,
}

impl Config {
    /// Adds one `<quarter-points>` or `<index>:<quarter-points>` value.
    /// Quarter points must be 1-65535; a value above a hospital's maximum
    /// starts it at full health.
    pub fn with_value(mut self, value: &str) -> Result<Self, &'static str> {
        const ERROR: &str = "invalid_development_hospital_health";
        let parse = |text: &str| text.trim().parse::<u16>().map_err(|_| ERROR);
        match value.split_once(':') {
            Some((index, points)) => {
                let points = parse(points)?;
                if points == 0 || self.by_index.insert(parse(index)?, points).is_some() {
                    return Err(ERROR);
                }
            }
            None => {
                let points = parse(value)?;
                if points == 0 || self.all.replace(points).is_some() {
                    return Err(ERROR);
                }
            }
        }
        Ok(self)
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_none() && self.by_index.is_empty()
    }
    /// The starting quarter points for a hospital, if the lever sets one.
    pub fn for_index(&self, index: u16) -> Option<u16> {
        self.by_index.get(&index).copied().or(self.all)
    }
    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({"all_quarter_points":self.all,
            "by_index":self.by_index.iter().map(|(i, q)| (i.to_string(), *q)).collect::<BTreeMap<_, _>>()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_once_each() {
        let config = Config::default()
            .with_value("108")
            .unwrap()
            .with_value("3:500")
            .unwrap();
        assert_eq!(config.for_index(3), Some(500));
        assert_eq!(config.for_index(0), Some(108));
        assert!(config.clone().with_value("90").is_err(), "one default");
        assert!(config.clone().with_value("3:90").is_err(), "one per index");
        for bad in ["0", "1:0", "x", "70000", "1:"] {
            assert!(Config::default().with_value(bad).is_err(), "{bad}");
        }
        assert!(Config::default().is_empty());
    }
}
