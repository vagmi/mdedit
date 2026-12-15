//! HTTP sync server that stores vault files in Garage (S3 API).
//!
//! `protocol` will hold the wire types shared with `mdedit-sync-plugin`
//! (serde only); everything else sits behind the default `server` feature.
//! Arrives in M5.
