pub mod cricsheet;
pub mod live;
pub mod logistic;
pub mod metrics;
pub mod model;
pub mod replay;
pub mod server;
pub mod sportmonks;
pub mod state;
pub mod train;
pub mod trees;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
