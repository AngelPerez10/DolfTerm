//! [`dolf_project::read`] against the real `git`, which is only run here.
#![allow(clippy::unwrap_used)]
// Short texts: what it costs to join them does not matter.
#![allow(clippy::format_collect, clippy::format_push_string)]

mod changes;
mod elsewhere;
mod hostile;
mod limits;
mod renames;
mod repo;
mod settings;
mod shapes;
mod slow;
mod unseen;
