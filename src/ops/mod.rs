pub mod fs;

use crate::capability::CapabilityManager;
use crate::error::SkillError;
use crate::types::Value;
use std::collections::BTreeMap;
use std::time::Instant;

pub struct OpContext<'a> {
    pub caps: &'a CapabilityManager,
    pub max_output_bytes: usize,
    pub output_bytes_used: &'a mut usize,
    pub deadline: Instant,
}

impl<'a> OpContext<'a> {
    pub fn check_deadline(&self) -> Result<(), SkillError> {
        if Instant::now() > self.deadline {
            return Err(SkillError::LimitExceeded(
                "execution exceeded limits.exec_timeout_sec".into(),
            ));
        }
        Ok(())
    }

    pub fn charge_output_bytes(&mut self, bytes: usize) -> Result<(), SkillError> {
        let next = self.output_bytes_used.saturating_add(bytes);
        if next > self.max_output_bytes {
            return Err(SkillError::LimitExceeded(format!(
                "output byte limit exceeded ({next} > {} bytes)",
                self.max_output_bytes
            )));
        }
        *self.output_bytes_used = next;
        Ok(())
    }
}

pub fn execute_op(
    op_name: &str,
    ctx: &mut OpContext<'_>,
    inputs: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, SkillError> {
    ctx.check_deadline()?;
    match op_name {
        "fs.glob" => fs::glob(ctx, inputs),
        "fs.stat" => fs::stat(ctx, inputs),
        "fs.read_text" => fs::read_text(ctx, inputs),
        "fs.sha256" => fs::sha256(ctx, inputs),
        "fs.write_text" => Err(SkillError::UnsupportedInMilestone(
            "fs.write_text requires staged writes and is scheduled for Milestone 3".into(),
        )),
        "image.inspect" | "image.optimize" | "image.validate" => {
            Err(SkillError::UnsupportedInMilestone(format!(
                "{op_name} is scheduled for Milestone 5 (feature 'ops-image')"
            )))
        }
        other => Err(SkillError::Validation(format!("unknown op {other:?}"))),
    }
}
