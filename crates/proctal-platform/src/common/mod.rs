//! Code shared by the Windows and macOS audio back ends: the 24 kHz framer and the
//! capture-thread to `Stream` bridge.

pub(crate) mod queue;
pub(crate) mod resample;
