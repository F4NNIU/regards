//! Folder rules: deterministic matching of a message's headers against
//! user-defined conditions, to sort incoming inbox mail into folders on this
//! device. Nothing leaves the computer.

use crate::headers::Person;
use serde::{Deserialize, Serialize};

/// Whether every condition must match, or any one of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

impl MatchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "all" => Some(Self::All),
            "any" => Some(Self::Any),
            _ => None,
        }
    }
}

/// Which header of a message a condition inspects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    From,
    To,
    Cc,
    Subject,
}

impl Field {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::From => "from",
            Self::To => "to",
            Self::Cc => "cc",
            Self::Subject => "subject",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "from" => Some(Self::From),
            "to" => Some(Self::To),
            "cc" => Some(Self::Cc),
            "subject" => Some(Self::Subject),
            _ => None,
        }
    }
}

/// How a condition compares the header's text with its value (case-insensitive).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    #[default]
    Contains,
    NotContains,
    Equals,
    StartsWith,
    EndsWith,
}

impl Operator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Contains => "contains",
            Self::NotContains => "not_contains",
            Self::Equals => "equals",
            Self::StartsWith => "starts_with",
            Self::EndsWith => "ends_with",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "contains" => Some(Self::Contains),
            "not_contains" => Some(Self::NotContains),
            "equals" => Some(Self::Equals),
            "starts_with" => Some(Self::StartsWith),
            "ends_with" => Some(Self::EndsWith),
            _ => None,
        }
    }
}

/// One test against a message header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub field: Field,
    pub op: Operator,
    pub value: String,
}

/// The parts of a message a rule looks at.
#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub from: Option<&'a Person>,
    pub to: &'a [Person],
    pub cc: &'a [Person],
    pub subject: &'a str,
}

/// Whether `candidate` satisfies `conditions` under `mode`.
/// An empty condition list never matches.
pub fn matches(mode: MatchMode, conditions: &[Condition], candidate: &Candidate<'_>) -> bool {
    if conditions.is_empty() {
        return false;
    }
    match mode {
        MatchMode::All => conditions.iter().all(|condition| matches_one(condition, candidate)),
        MatchMode::Any => conditions.iter().any(|condition| matches_one(condition, candidate)),
    }
}

/// Whether `candidate` satisfies one condition.
pub fn matches_one(condition: &Condition, candidate: &Candidate<'_>) -> bool {
    let needle = condition.value.trim().to_lowercase();
    if needle.is_empty() {
        return false;
    }
    match condition.field {
        Field::From => match_people(candidate.from.into_iter(), condition.op, &needle),
        Field::To => match_people(candidate.to.iter(), condition.op, &needle),
        Field::Cc => match_people(candidate.cc.iter(), condition.op, &needle),
        Field::Subject => match_text(candidate.subject, condition.op, &needle),
    }
}

fn match_people<'a>(people: impl Iterator<Item = &'a Person>, op: Operator, needle: &str) -> bool {
    let mut texts = Vec::new();
    for person in people {
        if let Some(address) = person.address.as_deref()
            && !address.is_empty()
        {
            texts.push(address);
        }
        if let Some(name) = person.name.as_deref()
            && !name.is_empty()
        {
            texts.push(name);
        }
    }
    match op {
        Operator::NotContains => texts.iter().all(|text| !text.to_lowercase().contains(needle)),
        _ => texts.iter().any(|text| match_text(text, op, needle)),
    }
}

fn match_text(haystack: &str, op: Operator, needle: &str) -> bool {
    let value = haystack.trim().to_lowercase();
    match op {
        Operator::Contains => value.contains(needle),
        Operator::NotContains => !value.contains(needle),
        Operator::Equals => value == needle,
        Operator::StartsWith => value.starts_with(needle),
        Operator::EndsWith => value.ends_with(needle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: Option<&str>, address: Option<&str>) -> Person {
        Person {
            name: name.map(str::to_owned),
            address: address.map(str::to_owned),
        }
    }

    fn condition(field: Field, op: Operator, value: &str) -> Condition {
        Condition {
            field,
            op,
            value: value.into(),
        }
    }

    #[test]
    fn matches_sender_recipients_and_subject_case_insensitively() {
        let from = person(Some("GitHub Notifications"), Some("notifications@github.com"));
        let to = [person(Some("Ada"), Some("ada@example.org"))];
        let cc = [person(Some("Team"), Some("eng@example.org"))];
        let mail = Candidate {
            from: Some(&from),
            to: &to,
            cc: &cc,
            subject: "[regards] Pull request #42: 财务报表",
        };

        assert!(matches_one(
            &condition(Field::From, Operator::EndsWith, "@GITHUB.COM"),
            &mail
        ));
        assert!(matches_one(
            &condition(Field::From, Operator::Contains, "github"),
            &mail
        ));
        assert!(matches_one(
            &condition(Field::From, Operator::Equals, "notifications@github.com"),
            &mail
        ));
        assert!(matches_one(
            &condition(Field::To, Operator::Equals, "ADA@EXAMPLE.ORG"),
            &mail
        ));
        assert!(matches_one(&condition(Field::Cc, Operator::Contains, "eng@"), &mail));
        assert!(matches_one(
            &condition(Field::Subject, Operator::StartsWith, "[REGARDS]"),
            &mail
        ));
        assert!(matches_one(
            &condition(Field::Subject, Operator::Contains, "财务"),
            &mail
        ));
        assert!(matches_one(
            &condition(Field::Subject, Operator::NotContains, "urgent"),
            &mail
        ));
        assert!(!matches_one(
            &condition(Field::Subject, Operator::NotContains, "pull request"),
            &mail
        ));
    }

    #[test]
    fn all_and_any_combine_conditions() {
        let from = person(None, Some("billing@cloud.example"));
        let mail = Candidate {
            from: Some(&from),
            to: &[],
            cc: &[],
            subject: "Monthly invoice",
        };
        let both = [
            condition(Field::From, Operator::EndsWith, "@cloud.example"),
            condition(Field::Subject, Operator::Contains, "invoice"),
        ];
        assert!(matches(MatchMode::All, &both, &mail));
        assert!(matches(MatchMode::Any, &both, &mail));

        let mixed = [
            condition(Field::From, Operator::EndsWith, "@cloud.example"),
            condition(Field::Subject, Operator::Contains, "receipt"),
        ];
        assert!(!matches(MatchMode::All, &mixed, &mail));
        assert!(matches(MatchMode::Any, &mixed, &mail));
        assert!(!matches(MatchMode::All, &[], &mail));
        assert!(!matches(MatchMode::Any, &[], &mail));
    }

    #[test]
    fn empty_fields_and_blank_values_behave_safely() {
        let mail = Candidate {
            from: None,
            to: &[],
            cc: &[],
            subject: "",
        };
        assert!(!matches_one(&condition(Field::From, Operator::Contains, "a"), &mail));
        assert!(matches_one(&condition(Field::From, Operator::NotContains, "a"), &mail));
        assert!(!matches_one(&condition(Field::To, Operator::Equals, "a"), &mail));
        assert!(matches_one(&condition(Field::Cc, Operator::NotContains, "a"), &mail));
        assert!(!matches_one(
            &condition(Field::Subject, Operator::Contains, "   "),
            &mail
        ));
    }

    #[test]
    fn not_contains_on_person_checks_both_name_and_address() {
        let from = person(Some("Newsletter Bot"), Some("news@shop.example"));
        let mail = Candidate {
            from: Some(&from),
            to: &[],
            cc: &[],
            subject: "Weekly digest",
        };
        assert!(!matches_one(
            &condition(Field::From, Operator::NotContains, "newsletter"),
            &mail
        ));
        assert!(!matches_one(
            &condition(Field::From, Operator::NotContains, "@shop.example"),
            &mail
        ));
        assert!(matches_one(
            &condition(Field::From, Operator::NotContains, "bank"),
            &mail
        ));
    }
}
