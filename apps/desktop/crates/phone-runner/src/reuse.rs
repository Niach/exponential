//! Prompt reuse between model calls: the tokens a model's memory already
//! holds are not read again. Every call renders the whole chat, but most of
//! it (system prompt, tools, earlier lines) is what the call before read, so
//! only what comes after the longest common prefix is decoded.
//!
//! Going back to that prefix is the catch. An attention KV cache just drops
//! its tail; a recurrent or hybrid model (Qwen 3.5) has one running state
//! that cannot be rolled back. So the cache saves that state at the prompt's
//! [cuts](crate::prompt::Prompt::cuts), the places the next prompt will most
//! likely still share, and rewinds to the last one inside the common prefix.

/// What the cache drives: one sequence of a model's memory.
pub trait Memory {
    type Token: Copy + PartialEq;
    /// The running state at one position.
    type State;

    /// Read `tokens` at `pos..`; `answer` = the last one's logits are wanted.
    fn decode(&mut self, tokens: &[Self::Token], pos: usize, answer: bool) -> Result<(), String>;
    /// Keep the first `len` tokens. `false` = this memory cannot (it is
    /// unchanged then).
    fn truncate(&mut self, len: usize) -> bool;
    /// The state after everything decoded so far (`None` = cannot).
    fn save(&mut self) -> Option<Self::State>;
    /// Back to `state`, saved after `len` tokens. `false` = it failed and
    /// the memory must be cleared.
    fn restore(&mut self, state: &Self::State, len: usize) -> bool;
    fn clear(&mut self);
}

/// What one prefill did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefill {
    /// Tokens the memory already held.
    pub reused: usize,
    /// Tokens read now.
    pub decoded: usize,
    /// `false` = stopped on the way.
    pub complete: bool,
}

/// States kept: the first (the system prompt) and the newest ones (20 MB
/// each for Qwen 3.5 2B).
const MAX_STATES: usize = 3;

/// What a [`Memory`] holds, and the states saved on the way.
pub struct PrefixCache<M: Memory> {
    tokens: Vec<M::Token>,
    /// Saved states by position, ascending.
    states: Vec<(usize, M::State)>,
}

impl<M: Memory> Default for PrefixCache<M> {
    fn default() -> Self {
        PrefixCache {
            tokens: Vec::new(),
            states: Vec::new(),
        }
    }
}

impl<M: Memory> PrefixCache<M> {
    /// The tokens in the memory.
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn clear(&mut self, memory: &mut M) {
        memory.clear();
        self.tokens.clear();
        self.states.clear();
    }

    /// Make the memory hold exactly `prompt` with its last logits ready,
    /// reading only what it does not hold yet, at most `batch` tokens at a
    /// time. `cuts` (ascending) are the positions worth a saved state. An
    /// error leaves the cache empty.
    pub fn prefill(
        &mut self,
        memory: &mut M,
        prompt: &[M::Token],
        cuts: &[usize],
        batch: usize,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Prefill, String> {
        let reused = self.rewind(memory, prompt);
        let mut done = Prefill {
            reused,
            ..Prefill::default()
        };
        while self.tokens.len() < prompt.len() {
            let pos = self.tokens.len();
            self.save_at(memory, cuts);
            if stopped() {
                return Ok(done);
            }
            let next_cut = cuts
                .iter()
                .copied()
                .find(|&cut| cut > pos && cut < prompt.len())
                .unwrap_or(prompt.len());
            let end = next_cut.min(pos + batch);
            self.decode(memory, &prompt[pos..end], end == prompt.len())?;
            done.decoded += end - pos;
        }
        done.complete = true;
        Ok(done)
    }

    /// Read one token the model just wrote.
    pub fn push(&mut self, memory: &mut M, token: M::Token) -> Result<(), String> {
        self.decode(memory, &[token], true)
    }

    fn decode(&mut self, memory: &mut M, tokens: &[M::Token], answer: bool) -> Result<(), String> {
        match memory.decode(tokens, self.tokens.len(), answer) {
            Ok(()) => {
                self.tokens.extend_from_slice(tokens);
                Ok(())
            }
            Err(err) => {
                self.clear(memory);
                Err(err)
            }
        }
    }

    fn save_at(&mut self, memory: &mut M, cuts: &[usize]) {
        let pos = self.tokens.len();
        if pos == 0 || !cuts.contains(&pos) || self.states.iter().any(|(at, _)| *at == pos) {
            return;
        }
        if let Some(state) = memory.save() {
            self.states.push((pos, state));
            if self.states.len() > MAX_STATES {
                self.states.remove(1);
            }
        }
    }

    /// Take the memory back to the longest prefix of `prompt` it can reach;
    /// its length comes back. At least one token is always left to read (the
    /// answer needs its logits).
    fn rewind(&mut self, memory: &mut M, prompt: &[M::Token]) -> usize {
        let common = self
            .tokens
            .iter()
            .zip(prompt)
            .take_while(|(held, wanted)| held == wanted)
            .count()
            .min(prompt.len().saturating_sub(1));
        self.states.retain(|(at, _)| *at <= common);
        if common == self.tokens.len() {
            return common;
        }
        if common > 0 && memory.truncate(common) {
            self.tokens.truncate(common);
            return common;
        }
        if let Some((at, state)) = self.states.last() {
            let at = *at;
            if memory.restore(state, at) {
                self.tokens.truncate(at);
                return at;
            }
        }
        self.clear(memory);
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A memory whose "state" is the tokens themselves, so a wrong rewind
    /// shows. `recurrent` = it cannot drop its tail, as Qwen 3.5.
    #[derive(Default)]
    struct Fake {
        recurrent: bool,
        held: Vec<u32>,
        read: Vec<u32>,
        fail: bool,
    }

    impl Memory for Fake {
        type Token = u32;
        type State = Vec<u32>;

        fn decode(&mut self, tokens: &[u32], pos: usize, _answer: bool) -> Result<(), String> {
            assert_eq!(pos, self.held.len());
            if self.fail {
                return Err("no".to_string());
            }
            self.held.extend(tokens);
            self.read.extend(tokens);
            Ok(())
        }
        fn truncate(&mut self, len: usize) -> bool {
            if !self.recurrent {
                self.held.truncate(len);
            }
            !self.recurrent
        }
        fn save(&mut self) -> Option<Vec<u32>> {
            Some(self.held.clone())
        }
        fn restore(&mut self, state: &Vec<u32>, len: usize) -> bool {
            assert_eq!(state.len(), len);
            self.held = state.clone();
            true
        }
        fn clear(&mut self) {
            self.held.clear();
        }
    }

    fn run(cache: &mut PrefixCache<Fake>, memory: &mut Fake, prompt: &[u32], cuts: &[usize]) -> Prefill {
        memory.read.clear();
        let done = cache.prefill(memory, prompt, cuts, 4, &|| false).unwrap();
        assert!(done.complete);
        assert_eq!(memory.held, prompt);
        assert_eq!(memory.read, prompt[done.reused..]);
        done
    }

    #[test]
    fn a_second_call_reads_only_the_new_tokens() {
        for recurrent in [false, true] {
            let mut memory = Fake {
                recurrent,
                ..Fake::default()
            };
            let mut cache = PrefixCache::default();
            // system 1..=6, the person's line 7 8, the answer opens with 50.
            let first = run(&mut cache, &mut memory, &[1, 2, 3, 4, 5, 6, 7, 8, 50], &[6, 8]);
            assert_eq!((first.reused, first.decoded), (0, 9));
            // The model calls a tool; its result continues the same tokens.
            cache.push(&mut memory, 60).unwrap();
            let tool = [1, 2, 3, 4, 5, 6, 7, 8, 50, 60, 70, 71, 50];
            let second = run(&mut cache, &mut memory, &tool, &[6, 8]);
            assert_eq!((second.reused, second.decoded), (10, 3));
            // The next turn renders the exchange without its opening (50).
            let next = [1, 2, 3, 4, 5, 6, 7, 8, 60, 70, 71, 9, 50];
            let third = run(&mut cache, &mut memory, &next, &[6, 12]);
            assert_eq!((third.reused, third.decoded), (8, 5));
            // The history window moved: the system prompt is still held.
            let moved = [1, 2, 3, 4, 5, 6, 70, 71, 9, 50];
            assert_eq!(run(&mut cache, &mut memory, &moved, &[6, 9]).reused, 6);
        }
    }

    #[test]
    fn the_same_prompt_still_reads_a_token_for_its_logits() {
        let mut memory = Fake::default();
        let mut cache = PrefixCache::default();
        run(&mut cache, &mut memory, &[1, 2, 3], &[2]);
        assert_eq!(run(&mut cache, &mut memory, &[1, 2, 3], &[2]).decoded, 1);
        memory.recurrent = true;
        assert_eq!(run(&mut cache, &mut memory, &[1, 2, 3], &[2]).decoded, 1);
        // Nothing in common: from the start.
        assert_eq!(run(&mut cache, &mut memory, &[9, 2, 3], &[2]).reused, 0);
    }

    #[test]
    fn the_system_state_outlives_many_turns() {
        let mut memory = Fake {
            recurrent: true,
            ..Fake::default()
        };
        let mut cache = PrefixCache::default();
        let mut prompt = vec![1, 2];
        for turn in 10..20 {
            prompt.push(turn);
            let cut = prompt.len();
            prompt.push(50);
            run(&mut cache, &mut memory, &prompt, &[2, cut]);
            prompt.pop();
        }
        assert!(cache.states.len() <= MAX_STATES);
        assert_eq!(run(&mut cache, &mut memory, &[1, 2, 99, 50], &[2, 3]).reused, 2);
    }

    #[test]
    fn a_stop_keeps_what_was_read_and_a_failure_keeps_nothing() {
        let mut memory = Fake::default();
        let mut cache = PrefixCache::default();
        let polls = std::cell::Cell::new(0);
        let stopped = || {
            polls.set(polls.get() + 1);
            polls.get() > 1
        };
        let prompt = [1, 2, 3, 4, 5, 6];
        let done = cache.prefill(&mut memory, &prompt, &[], 4, &stopped).unwrap();
        assert!(!done.complete);
        assert_eq!(run(&mut cache, &mut memory, &prompt, &[]).reused, 4);

        memory.fail = true;
        assert!(cache.push(&mut memory, 7).is_err());
        memory.fail = false;
        assert!(cache.is_empty());
        assert_eq!(run(&mut cache, &mut memory, &prompt, &[]).reused, 0);
    }
}
