//! What wgpu reports outside of a call's result, such as running out of GPU
//! memory. Without a handler it panics.
use std::sync::{Arc, Mutex, PoisonError};

/// The first error a device reported since it was last asked.
#[derive(Clone, Default)]
pub(super) struct DeviceErrors(Arc<Mutex<Option<String>>>);

impl DeviceErrors {
    /// Collects the errors of `device` from now on.
    pub fn of(device: &wgpu::Device) -> Self {
        let errors = Self::default();
        let reported = errors.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            reported.report(&error);
        }));
        errors
    }

    /// Later errors often only follow from the first one, which is kept.
    fn report(&self, error: &wgpu::Error) {
        let mut first = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        first.get_or_insert_with(|| match error {
            wgpu::Error::OutOfMemory { .. } => "Not enough free GPU memory".to_owned(),
            _ => format!("GPU error: {error}"),
        });
    }

    /// Fails with the error reported since the last call, if any.
    pub fn check(&self) -> anyhow::Result<()> {
        match self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
            Some(error) => Err(anyhow::Error::msg(error)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DeviceErrors;

    #[test]
    fn the_first_error_is_told_once() {
        let errors = DeviceErrors::default();
        errors.check().unwrap();
        errors.report(&wgpu::Error::OutOfMemory {
            source: "4 GiB".into(),
        });
        errors.report(&wgpu::Error::Validation {
            source: "".into(),
            description: "the buffer is invalid".into(),
        });
        let error = errors.check().unwrap_err().to_string();
        assert_eq!(error, "Not enough free GPU memory");
        errors.check().unwrap();
    }
}
