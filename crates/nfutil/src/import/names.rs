// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Names of the new project: C identifiers, unique per kind of node.

use std::collections::BTreeSet;

use nf_core::model::{MAX_NAME_BYTES, Name};

/// Name that an item of the netlist asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted<'a> {
    /// Name of the netlist, which the item keeps where possible.
    Given(&'a str),
    /// Name for an item without one.
    Suggested(&'a str),
}

/// Returns one name per item, all different and none of `taken`.
///
/// Every given name that is valid and free stays. The other names are changed,
/// in the order of the items: a character that an identifier cannot have
/// becomes `_`, and a number makes the name unique. A changed name is none of
/// `avoided`, which a given name can be.
pub fn assign(
    items: &[Wanted<'_>],
    mut taken: BTreeSet<String>,
    avoided: BTreeSet<String>,
) -> Vec<Name> {
    let mut keep = |item: &Wanted<'_>| match item {
        Wanted::Given(text) => {
            Name::new(text).filter(|name| taken.insert(name.as_str().to_owned()))
        }
        Wanted::Suggested(_) => None,
    };
    let kept: Vec<Option<Name>> = items.iter().map(&mut keep).collect();
    taken.extend(avoided);
    let names = items.iter().zip(kept).map(|(item, kept)| {
        let (Wanted::Given(text) | Wanted::Suggested(text)) = item;
        kept.unwrap_or_else(|| free(text, &mut taken))
    });
    names.collect()
}

fn free(text: &str, taken: &mut BTreeSet<String>) -> Name {
    let base = identifier(text, MAX_NAME_BYTES);
    if taken.insert(base.as_str().to_owned()) {
        return base;
    }
    let numbered = (2..).find_map(|number: usize| {
        let suffix = format!("_{number}");
        let mut name = base.as_str().to_owned();
        name.truncate(MAX_NAME_BYTES - suffix.len());
        name.push_str(&suffix);
        let name = Name::new(&name)?;
        taken.insert(name.as_str().to_owned()).then_some(name)
    });
    numbered.expect("the numbers do not end")
}

/// Changes `text` into a name of at most `limit` bytes.
pub fn identifier(text: &str, limit: usize) -> Name {
    let to_valid = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    let mut name: String = text.chars().map(to_valid).take(limit).collect();
    if Name::new(&name).is_none() {
        // Empty, a digit first, or a word that KDL reserves.
        name.insert(0, '_');
        name.truncate(limit);
    }
    Name::new(&name).expect("an underscore and valid characters are a name")
}

#[cfg(test)]
mod tests {
    use super::Wanted::{Given, Suggested};
    use super::{Wanted, assign, identifier};
    use std::collections::BTreeSet;

    fn names(items: &[Wanted<'_>], taken: &[&str]) -> Vec<String> {
        let taken: BTreeSet<_> = taken.iter().map(|name| (*name).to_owned()).collect();
        let names = assign(items, taken, BTreeSet::new());
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn valid_names_stay_and_the_others_give_way() {
        let items = [
            Suggested("servo"),
            Given("a/b"),
            Given("servo"),
            Given("a_b"),
            Suggested("servo"),
            Given("servo"),
        ];
        assert_eq!(
            names(&items, &["servo_2"]),
            ["servo_3", "a_b_2", "servo", "a_b", "servo_4", "servo_5"]
        );
        assert_eq!(names(&[Given("ext")], &["ext"]), ["ext_2"]);
    }

    #[test]
    fn changed_names_avoid_what_given_names_can_be() {
        let avoided = BTreeSet::from(["a_b".to_owned(), "c".to_owned()]);
        let items = [Given("a/b"), Given("c"), Given("c"), Suggested("a_b")];
        let names = assign(&items, BTreeSet::new(), avoided);
        let names: Vec<_> = names.iter().map(|name| name.as_str()).collect();
        assert_eq!(names, ["a_b_2", "c", "c_2", "a_b_3"]);
    }

    #[test]
    fn identifiers_are_valid_and_short() {
        for (text, expected) in [
            ("1a", "_1a"),
            ("", "_"),
            ("true", "_true"),
            ("x-y.z", "x_y_z"),
        ] {
            assert_eq!(identifier(text, 64).as_str(), expected);
        }
        let long = "n".repeat(70);
        assert_eq!(identifier(&long, 31).as_str(), &long[..31]);
        let found = names(&[Given(&long), Given(&long)], &[]);
        assert_eq!(found, [long[..64].to_owned(), format!("{}_2", &long[..62])]);
    }
}
