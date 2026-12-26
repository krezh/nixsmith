//! What several pages use.

mod band;
mod blank;
mod copy;
mod dialog;
mod each;
mod loading;
mod state;

pub use band::{Section, band, page, set_title};
pub use blank::{blank, no_answer, not_found};
pub use copy::Copy;
pub use dialog::{Ask, Dialog};
pub use each::each;
pub use loading::loading;
pub use state::state;
