//! Single-instance contract for the resident launcher process.

pub enum InstanceAcquisition {
    Primary(PrimaryInstance),
    AlreadyRunning,
}

pub struct PrimaryInstance {
    _private: (),
}

/// The current macOS adapter does not yet coordinate an existing instance.
pub fn acquire<F>(_on_show: F) -> Result<InstanceAcquisition, String>
where
    F: Fn() + Send + 'static,
{
    Ok(InstanceAcquisition::Primary(PrimaryInstance {
        _private: (),
    }))
}

pub fn signal_existing() -> Result<(), String> {
    Ok(())
}
