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
