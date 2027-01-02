//! What several pages use.

mod band;
mod blank;
mod copy;
mod dialog;
mod each;
mod fold;
mod loading;
mod log_box;
mod more;
mod state;
mod title;

pub use band::{Section, band, page, set_title};
pub use blank::{blank, no_answer, not_found};
pub use copy::Copy;
pub use dialog::{Ask, Dialog};
pub use each::each;
pub use fold::{chevron, fold};
pub use loading::loading;
pub use log_box::LogBox;
pub use more::more;
pub use state::state;
pub use title::commit_title;
