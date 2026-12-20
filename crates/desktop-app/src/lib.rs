//! UI-independent state, commands, and transactions for the CrabHosts desktop.
//!
//! The GPUI and Slint shells must not reimplement these safety boundaries:
//! profiles and activation are device-local, system writes require an explicit
//! plan confirmation, and preferences fail closed on corrupt state.

pub mod cli_install;
pub mod controller;
pub mod helper;
pub mod login_item;
pub mod preferences;
pub mod search;

pub use controller::{
    ApplyAuthorization, ApplyConfirmation, ApplyRequest, AuthorizedApply, CreateProfileReport,
    DeleteProfileReport, DesktopController, EntryEdit, EntryView, ImportReport, PlanPreview,
    PreferenceOutcome, ProfileView, draft_entry,
};
pub use helper::{HelperAction, HelperState, HelperStatus};
pub use login_item::LoginItemStatus;
pub use preferences::{CloseAction, ColorTheme, Density, DesktopPreferences, MotionPreference};
pub use search::{SearchEntryView, SearchMatch, matches_entry_query};
