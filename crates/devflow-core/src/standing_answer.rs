//! Operator standing answers (#379): `[[standing_answer]]` rules in
//! `devflow.toml` that answer a matching agent question before auto-answer and
//! without a gate, recorded as `rule:<name>`.
//!
//! Pure: no I/O; the caller reads the rules and records the answer.

use crate::question::{QuestionKind, QuestionSpec};

/// The `answered_by` prefix of a rule answer: `rule:<name>`.
pub const RULE_ANSWERER_PREFIX: &str = "rule:";

/// The longest rule name.
pub const RULE_NAME_MAX: usize = 32;

/// Whether `name` is a rule name: 1 to [`RULE_NAME_MAX`] of `[a-z0-9_-]`,
/// starting with a letter or digit (the agent-name charset).
#[must_use]
pub fn is_rule_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= RULE_NAME_MAX
        && chars
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// One `[[standing_answer]]` rule as the operator wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StandingAnswer {
    /// The rule's name, recorded as `rule:<name>`.
    pub name: String,
    /// The text a question must start with, byte for byte.
    pub question_prefix: String,
    /// The option the rule answers with.
    pub answer: RuleAnswer,
}

impl StandingAnswer {
    /// The `answered_by` of this rule's answers: `rule:<name>`.
    #[must_use]
    pub fn answered_by(&self) -> String {
        format!("{RULE_ANSWERER_PREFIX}{}", self.name)
    }

    /// The option id this rule names.
    fn option_id(&self) -> &str {
        match &self.answer {
            RuleAnswer::Recommended(id) | RuleAnswer::Option(id) => id,
        }
    }
}

/// What a rule answers with.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RuleAnswer {
    /// This option, only when the agent recommends it (`recommended = "<id>"`).
    Recommended(String),
    /// This option, whatever the agent recommends (`option = "<id>"`).
    Option(String),
}

/// What the rules make of one question.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RuleMatch {
    /// The rule `rule` (the first in file order naming the option) answers
    /// with `option_id`.
    Answer {
        /// The answering rule's name.
        rule: String,
        /// The option it answers with.
        option_id: String,
    },
    /// Rules matched the question's text but step aside, for `reason`; the
    /// question goes on to auto-answer or the gate as if none had matched.
    Skipped {
        /// Why no rule answers.
        reason: SkipReason,
        /// The matching rules, in file order.
        rules: Vec<String>,
    },
    /// A `recommended` rule matched the question's text but the agent did not
    /// recommend the rule's option, so the question must reach the operator
    /// (#379); recorded with [`SkipReason::RecommendationDiffers`].
    ToOperator {
        /// The rules whose recommendation did not hold, in file order.
        rules: Vec<String>,
    },
    /// No rule matched.
    NoMatch,
}

/// Why matching rules did not answer, as `standing_answer_skipped` records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkipReason {
    /// Matching rules name different options.
    Conflict,
    /// A matching rule names an option the question does not offer.
    OptionNotOffered,
    /// A matching `recommended` rule's option is not the agent's recommendation.
    RecommendationDiffers,
}

impl SkipReason {
    /// The stable name recorded in the event log.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::OptionNotOffered => "option_not_offered",
            Self::RecommendationDiffers => "recommendation_differs",
        }
    }
}

/// Match `spec` against `rules` (in file order). A `blocking-human` question
/// never matches (D-09). Among the rules whose prefix the question starts
/// with: a `recommended` rule whose option is not the recommendation sends
/// the question to the operator; then an option not offered, or rules naming
/// different options, skip every rule (D-10); otherwise the first rule answers.
#[must_use]
pub fn match_rules(spec: &QuestionSpec, rules: &[StandingAnswer]) -> RuleMatch {
    if spec.kind == QuestionKind::BlockingHuman {
        return RuleMatch::NoMatch;
    }
    let candidates: Vec<&StandingAnswer> = rules
        .iter()
        .filter(|rule| spec.question.starts_with(&rule.question_prefix))
        .collect();
    let Some(first) = candidates.first() else {
        return RuleMatch::NoMatch;
    };
    let names = |rules: &[&StandingAnswer]| rules.iter().map(|rule| rule.name.clone()).collect();
    let differs: Vec<&StandingAnswer> = candidates
        .iter()
        .copied()
        .filter(|rule| match &rule.answer {
            RuleAnswer::Recommended(id) => spec.recommended.as_deref() != Some(id.as_str()),
            RuleAnswer::Option(_) => false,
        })
        .collect();
    if !differs.is_empty() {
        return RuleMatch::ToOperator {
            rules: names(&differs),
        };
    }
    let offered = |id: &str| spec.options.iter().any(|option| option.id == id);
    if candidates.iter().any(|rule| !offered(rule.option_id())) {
        return RuleMatch::Skipped {
            reason: SkipReason::OptionNotOffered,
            rules: names(&candidates),
        };
    }
    if candidates
        .iter()
        .any(|rule| rule.option_id() != first.option_id())
    {
        return RuleMatch::Skipped {
            reason: SkipReason::Conflict,
            rules: names(&candidates),
        };
    }
    RuleMatch::Answer {
        rule: first.name.clone(),
        option_id: first.option_id().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "Research before planning";
    const QUESTION: &str = "Research before planning? This phase has no research yet.";

    /// A question asking `question` of `kind`, offering `research` and `skip`.
    fn spec_of(question: &str, kind: &str, recommended: Option<&str>) -> QuestionSpec {
        let mut arguments = serde_json::json!({
            "question": question,
            "options": [{ "id": "research", "label": "R" }, { "id": "skip", "label": "S" }],
            "kind": kind,
        });
        if let Some(recommended) = recommended {
            arguments["recommended"] = serde_json::json!(recommended);
        }
        QuestionSpec::from_arguments(&arguments).expect("a valid question")
    }

    fn decision(recommended: Option<&str>) -> QuestionSpec {
        spec_of(QUESTION, "decision", recommended)
    }

    fn rule(name: &str, answer: RuleAnswer) -> StandingAnswer {
        StandingAnswer {
            name: name.to_string(),
            question_prefix: PREFIX.to_string(),
            answer,
        }
    }

    fn recommended(name: &str, id: &str) -> StandingAnswer {
        rule(name, RuleAnswer::Recommended(id.to_string()))
    }

    fn option(name: &str, id: &str) -> StandingAnswer {
        rule(name, RuleAnswer::Option(id.to_string()))
    }

    fn answer(rule: &str, option_id: &str) -> RuleMatch {
        RuleMatch::Answer {
            rule: rule.to_string(),
            option_id: option_id.to_string(),
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_blocking_human_question_never_matches() {
        let spec = spec_of(QUESTION, "blocking-human", Some("research"));
        let rules = [recommended("research-first", "research")];
        assert_eq!(match_rules(&spec, &rules), RuleMatch::NoMatch);
        // Control: the same question as a decision is answered.
        assert_eq!(
            match_rules(&decision(Some("research")), &rules),
            answer("research-first", "research")
        );
    }

    #[test]
    fn a_recommended_rule_needs_the_named_recommendation() {
        let rules = [recommended("research-first", "research")];
        assert_eq!(
            match_rules(&decision(Some("skip")), &rules),
            RuleMatch::ToOperator {
                rules: names(&["research-first"])
            }
        );
        assert_eq!(
            match_rules(&decision(Some("research")), &rules),
            answer("research-first", "research")
        );
    }

    #[test]
    fn a_question_without_a_recommendation_goes_to_the_operator() {
        let rules = [recommended("research-first", "research")];
        assert_eq!(
            match_rules(&decision(None), &rules),
            RuleMatch::ToOperator {
                rules: names(&["research-first"])
            }
        );
    }

    #[test]
    fn a_recommendation_mismatch_wins_over_an_applying_rule() {
        let rules = [
            option("always-research", "research"),
            recommended("research-first", "research"),
        ];
        assert_eq!(
            match_rules(&decision(Some("skip")), &rules),
            RuleMatch::ToOperator {
                rules: names(&["research-first"])
            }
        );
    }

    #[test]
    fn a_fixed_option_rule_answers_when_offered() {
        let rules = [option("always-skip", "skip")];
        assert_eq!(
            match_rules(&decision(Some("research")), &rules),
            answer("always-skip", "skip")
        );
    }

    #[test]
    fn a_fixed_option_not_offered_is_skipped() {
        let rules = [option("always-defer", "defer")];
        assert_eq!(
            match_rules(&decision(None), &rules),
            RuleMatch::Skipped {
                reason: SkipReason::OptionNotOffered,
                rules: names(&["always-defer"])
            }
        );
    }

    #[test]
    fn two_rules_naming_the_same_option_answer_with_the_first() {
        let rules = [
            option("first", "research"),
            recommended("second", "research"),
        ];
        assert_eq!(
            match_rules(&decision(Some("research")), &rules),
            answer("first", "research")
        );
    }

    #[test]
    fn two_rules_naming_different_options_conflict() {
        let rules = [option("a", "research"), option("b", "skip")];
        assert_eq!(
            match_rules(&decision(None), &rules),
            RuleMatch::Skipped {
                reason: SkipReason::Conflict,
                rules: names(&["a", "b"])
            }
        );
    }

    #[test]
    fn a_prefix_match_is_exact_and_case_sensitive() {
        let rules = [option("always-research", "research")];
        for question in [
            "research before planning? lower case",
            " Research before planning? leading space",
        ] {
            assert_eq!(
                match_rules(&spec_of(question, "decision", None), &rules),
                RuleMatch::NoMatch,
                "{question:?}"
            );
        }
        assert_eq!(
            match_rules(&spec_of(QUESTION, "decision", None), &rules),
            answer("always-research", "research")
        );
    }

    #[test]
    fn rule_names_follow_the_agent_name_charset() {
        assert!(is_rule_name("research-first"));
        assert!(is_rule_name(&"a".repeat(RULE_NAME_MAX)));
        for bad in ["Research", "-x", &"a".repeat(RULE_NAME_MAX + 1), ""] {
            assert!(!is_rule_name(bad), "{bad:?}");
        }
    }
}
