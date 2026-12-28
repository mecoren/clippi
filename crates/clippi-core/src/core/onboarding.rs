//! First-run onboarding state machine: three feature steps, skippable, reopenable.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingStep {
    Hotkey,
    QuickWindow,
    CleanPaste,
}

impl OnboardingStep {
    pub const ALL: [Self; 3] = [Self::Hotkey, Self::QuickWindow, Self::CleanPaste];

    pub fn index(self) -> usize {
        match self {
            Self::Hotkey => 0,
            Self::QuickWindow => 1,
            Self::CleanPaste => 2,
        }
    }

    pub fn next(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    pub fn prev(self) -> Option<Self> {
        self.index()
            .checked_sub(1)
            .and_then(|index| Self::ALL.get(index).copied())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingState {
    step: OnboardingStep,
    active: bool,
}

impl OnboardingState {
    /// Show onboarding on first run only.
    pub fn first_run(completed: bool) -> Option<Self> {
        if completed {
            None
        } else {
            Some(Self {
                step: OnboardingStep::Hotkey,
                active: true,
            })
        }
    }

    /// Reopen from settings.
    pub fn reopen() -> Self {
        Self {
            step: OnboardingStep::Hotkey,
            active: true,
        }
    }

    pub fn step(&self) -> OnboardingStep {
        self.step
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn advance(&mut self) -> bool {
        match self.step.next() {
            Some(step) => {
                self.step = step;
                true
            }
            None => {
                self.active = false;
                false
            }
        }
    }

    pub fn prev(&mut self) -> bool {
        match self.step.prev() {
            Some(step) => {
                self.step = step;
                true
            }
            None => false,
        }
    }

    pub fn skip(&mut self) {
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_starts_on_hotkey_and_walks_three_steps() {
        let mut state = OnboardingState::first_run(false).unwrap();
        assert_eq!(state.step(), OnboardingStep::Hotkey);
        assert!(state.advance());
        assert_eq!(state.step(), OnboardingStep::QuickWindow);
        assert!(state.advance());
        assert_eq!(state.step(), OnboardingStep::CleanPaste);
        assert!(!state.advance());
        assert!(!state.is_active());
    }

    #[test]
    fn completed_first_run_is_hidden_and_reopen_restarts() {
        assert!(OnboardingState::first_run(true).is_none());
        let reopened = OnboardingState::reopen();
        assert_eq!(reopened.step(), OnboardingStep::Hotkey);
        assert!(reopened.is_active());
    }

    #[test]
    fn skip_closes_and_prev_stops_at_first() {
        let mut state = OnboardingState::first_run(false).unwrap();
        assert!(!state.prev());
        state.skip();
        assert!(!state.is_active());
        assert_eq!(state.step(), OnboardingStep::Hotkey);
    }
}
