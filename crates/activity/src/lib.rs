//! Carries what members do to the modules that reward it, and keeps every total in
//! step with the activity ledger.

pub mod ledger;
mod module;
mod worker;

pub use module::ActivityModule;
pub use worker::ActivityWorker;
