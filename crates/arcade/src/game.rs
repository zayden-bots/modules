#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Game {
    Pie,
    Hangman,
    Scramble,
}

impl Game {
    pub const ALL: [Self; 3] = [Self::Pie, Self::Hangman, Self::Scramble];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pie => "pie",
            Self::Hangman => "hangman",
            Self::Scramble => "scramble",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pie => "Pie Catch",
            Self::Hangman => "Hangman",
            Self::Scramble => "Word Scramble",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.as_str() == s)
    }
}
