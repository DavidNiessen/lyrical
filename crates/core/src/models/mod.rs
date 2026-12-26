//! Speech models that run on the DJ's own machine through ONNX Runtime.

pub mod align;
pub mod download;
pub mod separate;
pub mod transcribe;

use std::path::Path;

use ort::environment::Environment;
use ort::ep;
use ort::session::Session;
use parking_lot::Mutex;

use crate::error::{Error, Result};

impl<T> From<ort::Error<T>> for Error {
    fn from(error: ort::Error<T>) -> Self {
        Error::Model(error.to_string())
    }
}

/// Where models run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Processor {
    /// The graphics card when the system offers one, the processor otherwise.
    Auto,
    Cpu,
}

/// ONNX Runtime allows one environment per process, also after it was
/// dropped. So the first one stays.
fn environment() -> Result<Environment> {
    static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);
    let mut kept = ENVIRONMENT.lock();
    if let Some(environment) = &*kept {
        return Ok(environment.clone());
    }
    let environment = ort::init()
        .with_name("lyrical")
        .with_telemetry(false)
        .build()?;
    Ok(kept.insert(environment).clone())
}

/// Shared runtime for all models.
#[derive(Clone)]
pub struct Runtime {
    environment: Environment,
    processor: Processor,
}

impl Runtime {
    pub fn new(processor: Processor) -> Result<Self> {
        Ok(Self {
            environment: environment()?,
            processor,
        })
    }

    pub(crate) fn load(&self, model: &Path, accelerate: bool) -> Result<Session> {
        self.load_shaped(model, accelerate, &[])
    }

    /// Loads a model with some of its open dimensions fixed, which lets
    /// graphics drivers compile it once instead of on every call.
    pub(crate) fn load_shaped(
        &self,
        model: &Path,
        accelerate: bool,
        dimensions: &[(&str, i64)],
    ) -> Result<Session> {
        let mut builder = Session::builder(&self.environment)?;
        for (name, size) in dimensions {
            builder = builder.with_dimension_override(name, *size)?;
        }
        if accelerate && self.processor == Processor::Auto {
            builder = builder
                .with_execution_providers([ep::WebGPU::default().build().error_on_failure()])?;
        }
        Ok(builder.commit_from_file(model)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_again_after_a_rest() {
        drop(Runtime::new(Processor::Cpu).unwrap());
        drop(Runtime::new(Processor::Auto).unwrap());
    }
}
