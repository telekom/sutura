#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OwnerPolicy {
    #[default]
    Full,
    Groups,
    Off,
}

impl OwnerPolicy {
    pub fn parse(value: Option<&str>) -> Result<Self, InvalidOwnerPolicy> {
        match value.unwrap_or("full") {
            "full" => Ok(Self::Full),
            "groups" => Ok(Self::Groups),
            "off" => Ok(Self::Off),
            _ => Err(InvalidOwnerPolicy),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expected full, groups, or off")]
pub struct InvalidOwnerPolicy;
