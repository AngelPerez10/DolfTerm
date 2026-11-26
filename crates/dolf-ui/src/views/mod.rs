//! Full-pane views drawn onto a `Canvas`: New session (and, later, Agent usage).

mod new_session;

pub use new_session::{NewSessionHit, NewSessionLayout, NewSessionModel, draw_new_session};
