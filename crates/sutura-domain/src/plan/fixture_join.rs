#![cfg(test)]

use super::{Model, PlanJoin, Relationship, TableName};

impl PlanJoin {
    pub(super) fn hop(relationship: &Relationship, origin: &TableName, target: &Model) -> Self {
        Self::try_hop(relationship, origin, target).expect("the fixture target is executable")
    }
}
