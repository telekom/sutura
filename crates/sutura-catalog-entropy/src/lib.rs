#![forbid(unsafe_code)]
//! Entropy Data marketplace catalog.

pub mod annotation;
pub mod catalog;
pub mod concept;
pub mod document;
pub mod http;
pub mod model;
pub mod report;

#[cfg(test)]
mod document_tests;

#[cfg(test)]
mod catalog_tests;

mod metrics;

pub mod ossie;

mod relationships;
