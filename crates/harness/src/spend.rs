use crate::{ConversationSpend, SpendCoverage, TokenSpend};
use std::collections::HashMap;

impl TokenSpend {
    pub(crate) fn plus(self, other: Self) -> Self {
        let both = |left: Option<u64>, right: Option<u64>| Some(left?.saturating_add(right?));
        Self {
            input: self.input.saturating_add(other.input),
            output: self.output.saturating_add(other.output),
            cache_read: both(self.cache_read, other.cache_read),
            cache_write: both(self.cache_write, other.cache_write),
            reasoning: both(self.reasoning, other.reasoning),
        }
    }
}

pub(crate) struct RunningTotal {
    latest: Option<TokenSpend>,
    coverage: SpendCoverage,
}

impl RunningTotal {
    pub(crate) fn new(fresh_session: bool) -> Self {
        Self {
            latest: fresh_session.then(TokenSpend::default),
            coverage: if fresh_session {
                SpendCoverage::Complete
            } else {
                SpendCoverage::Partial
            },
        }
    }

    pub(crate) fn current(&self) -> Option<ConversationSpend> {
        self.latest.map(|tokens| ConversationSpend {
            tokens,
            coverage: self.coverage,
        })
    }

    pub(crate) fn observe(&mut self, total: TokenSpend) -> Option<ConversationSpend> {
        match self.latest {
            Some(latest) if total.total() < latest.total() => {
                if self.coverage == SpendCoverage::Partial {
                    return None;
                }
                self.coverage = SpendCoverage::Partial;
            }
            Some(latest) if latest == total => return None,
            _ => self.latest = Some(total),
        }
        self.current()
    }

    pub(crate) fn gap(&mut self) -> Option<ConversationSpend> {
        if self.coverage == SpendCoverage::Partial {
            return None;
        }
        self.coverage = SpendCoverage::Partial;
        self.current()
    }
}

pub(crate) struct MessageTotals {
    messages: HashMap<String, TokenSpend>,
    observed_from_start: bool,
    history_verified: bool,
    history_summarized: bool,
    gaps: bool,
    reported: Option<ConversationSpend>,
}

impl MessageTotals {
    pub(crate) fn new(fresh_session: bool) -> Self {
        Self {
            messages: HashMap::new(),
            observed_from_start: fresh_session,
            history_verified: false,
            history_summarized: false,
            gaps: false,
            reported: None,
        }
    }

    pub(crate) fn record(&mut self, key: Option<String>, spend: Option<TokenSpend>) {
        match (key, spend) {
            (Some(key), Some(spend)) => {
                self.messages.insert(key, spend);
            }
            _ => self.gaps = true,
        }
    }

    pub(crate) fn history_started(&mut self) {
        self.history_summarized = false;
    }

    pub(crate) fn history_summarized(&mut self) {
        self.history_summarized = true;
    }

    pub(crate) fn history_finished(&mut self) {
        if !self.history_summarized {
            self.history_verified = true;
        }
    }

    fn current(&self) -> ConversationSpend {
        ConversationSpend {
            tokens: self
                .messages
                .values()
                .copied()
                .reduce(TokenSpend::plus)
                .unwrap_or_default(),
            coverage: if (self.observed_from_start || self.history_verified) && !self.gaps {
                SpendCoverage::Complete
            } else {
                SpendCoverage::Partial
            },
        }
    }

    pub(crate) fn changed(&mut self) -> Option<ConversationSpend> {
        let current = self.current();
        (self.reported != Some(current)).then(|| {
            self.reported = Some(current);
            current
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ConversationSpend, MessageTotals, RunningTotal, SpendCoverage, TokenSpend};

    fn tokens(input: u64, output: u64) -> TokenSpend {
        TokenSpend {
            input,
            output,
            cache_read: Some(input / 2),
            cache_write: None,
            reasoning: Some(output / 2),
        }
    }

    #[test]
    fn token_spend_input_counts_cached_prompt_tokens_so_total_is_input_plus_output() {
        let sum = tokens(100, 10).plus(tokens(300, 30));
        assert_eq!(sum.total(), 440);
        assert_eq!(sum.cache_read, Some(200));
        assert_eq!(sum.reasoning, Some(20));
        assert_eq!(sum.cache_write, None, "unreported stays unreported");
        let unreported = TokenSpend {
            reasoning: None,
            ..tokens(1, 1)
        };
        assert_eq!(
            sum.plus(unreported).reasoning,
            None,
            "a sum missing one message's figure is not reported as a total"
        );
    }

    #[test]
    fn running_total_replaces_instead_of_adding_and_only_a_fresh_session_is_complete() {
        let mut fresh = RunningTotal::new(true);
        assert_eq!(
            fresh.current(),
            Some(ConversationSpend {
                tokens: TokenSpend::default(),
                coverage: SpendCoverage::Complete
            })
        );
        assert_eq!(
            fresh
                .observe(tokens(100, 10))
                .map(|spend| spend.tokens.total()),
            Some(110)
        );
        assert_eq!(
            fresh.observe(tokens(100, 10)),
            None,
            "a repeat is no change"
        );
        let latest = fresh.observe(tokens(250, 20)).unwrap();
        assert_eq!(latest.tokens.total(), 270, "cumulative, never summed");
        assert_eq!(latest.coverage, SpendCoverage::Complete);

        let mut resumed = RunningTotal::new(false);
        assert_eq!(resumed.current(), None, "earlier spend is unknown");
        assert_eq!(
            resumed.observe(tokens(40, 4)).map(|spend| spend.coverage),
            Some(SpendCoverage::Partial)
        );
    }

    #[test]
    fn running_total_that_goes_backwards_keeps_the_larger_total_and_turns_partial() {
        let mut total = RunningTotal::new(true);
        total.observe(tokens(500, 50));
        let reset = total.observe(TokenSpend::default()).unwrap();
        assert_eq!(reset.tokens.total(), 550);
        assert_eq!(reset.coverage, SpendCoverage::Partial);
        assert_eq!(total.observe(TokenSpend::default()), None);
        assert_eq!(total.gap(), None, "already partial");
        assert_eq!(
            RunningTotal::new(true).gap().map(|spend| spend.coverage),
            Some(SpendCoverage::Partial)
        );
        assert_eq!(
            total
                .observe(tokens(600, 60))
                .map(|spend| spend.tokens.total()),
            Some(660)
        );
    }

    #[test]
    fn message_totals_count_each_message_once_however_often_it_is_replayed() {
        let mut totals = MessageTotals::new(true);
        totals.record(Some("assistant:1".into()), Some(tokens(100, 10)));
        totals.record(Some("assistant:2".into()), Some(tokens(200, 20)));
        let live = totals.changed().unwrap();
        assert_eq!(live.tokens.total(), 330);
        assert_eq!(live.coverage, SpendCoverage::Complete);
        totals.history_started();
        totals.record(Some("assistant:1".into()), Some(tokens(100, 10)));
        totals.record(Some("assistant:2".into()), Some(tokens(200, 20)));
        totals.history_finished();
        assert_eq!(totals.changed(), None, "a history replay adds nothing");
    }

    #[test]
    fn resumed_message_totals_are_complete_only_after_an_unsummarized_full_history() {
        let mut totals = MessageTotals::new(false);
        totals.record(Some("assistant:9".into()), Some(tokens(10, 1)));
        assert_eq!(totals.changed().unwrap().coverage, SpendCoverage::Partial);
        totals.history_started();
        totals.record(Some("assistant:1".into()), Some(tokens(100, 10)));
        totals.history_finished();
        let loaded = totals.changed().unwrap();
        assert_eq!(loaded.coverage, SpendCoverage::Complete);
        assert_eq!(loaded.tokens.total(), 121);

        let mut compacted = MessageTotals::new(false);
        compacted.history_started();
        compacted.history_summarized();
        compacted.record(Some("assistant:5".into()), Some(tokens(100, 10)));
        compacted.history_finished();
        assert_eq!(
            compacted.changed().unwrap().coverage,
            SpendCoverage::Partial,
            "a compaction summary replaced messages whose spend is gone"
        );

        let mut unidentified = MessageTotals::new(true);
        unidentified.record(None, Some(tokens(1, 1)));
        assert_eq!(
            unidentified.changed().unwrap().coverage,
            SpendCoverage::Partial,
            "a message without identity cannot be deduplicated, so it is not counted"
        );
    }
}
