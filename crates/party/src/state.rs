use std::time::Duration;

use crate::action::Actions;
use crate::rating::Rating;
use crate::recent::RecentDraws;
use crate::round::RoundStore;
use crate::round::most_likely::MostLikely;
use crate::round::press_f::PressF;
use crate::round::tally::TallyRound;
use crate::round::trivia::TriviaSession;
use crate::settings::SettingsCache;
use crate::voice::Voice;

pub struct PartyState {
    pub actions: Actions,
    pub rating: Rating,
    pub voice: &'static Voice,
    pub settings: SettingsCache,
    pub recent: RecentDraws,
    pub tallies: RoundStore<TallyRound>,
    pub most_likely: RoundStore<MostLikely>,
    pub trivia: RoundStore<TriviaSession>,
    pub press_f: RoundStore<PressF>,
}

impl PartyState {
    #[must_use]
    pub fn new(rating: Rating) -> Self {
        Self {
            actions: Actions::new(),
            rating,
            voice: Voice::for_rating(rating),
            settings: SettingsCache::new(),
            recent: RecentDraws::new(),
            tallies: RoundStore::new(Duration::from_hours(1)),
            most_likely: RoundStore::new(Duration::from_hours(2)),
            trivia: RoundStore::new(Duration::from_hours(2)),
            press_f: RoundStore::new(Duration::from_hours(1)),
        }
    }
}
