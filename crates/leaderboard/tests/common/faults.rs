use crate::discord::{Discord, Route, lock};

impl Discord {
    pub(crate) fn fail(&self, route: Route, status: u16) {
        lock(&self.state).failing.insert(route, status);
    }

    pub(crate) fn heal(&self) {
        lock(&self.state).failing.clear();
    }
}
