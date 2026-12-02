use crate::error::SkillError;
use crate::types::{FieldSchema, Type};
use globset::Glob;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct OpParam {
    pub name: &'static str,
    pub ty: Type,
    pub required: bool,
}

#[derive(Clone, Debug)]
pub struct OpSignature {
    pub name: &'static str,
    pub inputs: Vec<OpParam>,
    pub outputs: BTreeMap<String, FieldSchema>,
}

fn field(ty: Type) -> FieldSchema {
    FieldSchema { ty, required: true }
}

fn obj_type(fields: Vec<(&str, Type)>) -> Type {
    let map = fields
        .into_iter()
        .map(|(k, v)| (k.to_string(), field(v)))
        .collect();
    Type::Object(map)
}

/// Looks up the static signature of a built-in `0.1.0` operation.
pub fn lookup_op(name: &str) -> Option<OpSignature> {
    let (inputs, out_fields): (Vec<OpParam>, Vec<(&str, Type)>) = match name {
        "fs.glob" => (
            vec![
                OpParam {
                    name: "root",
                    ty: Type::Path,
                    required: true,
                },
                OpParam {
                    name: "pattern",
                    ty: Type::String,
                    required: true,
                },
            ],
            vec![
                ("files", Type::List(Box::new(Type::Path))),
                ("count", Type::Integer),
            ],
        ),
        "fs.stat" => (
            vec![OpParam {
                name: "path",
                ty: Type::Path,
                required: true,
            }],
            vec![
                ("exists", Type::Boolean),
                ("size_bytes", Type::Integer),
                ("is_file", Type::Boolean),
            ],
        ),
        "fs.read_text" => (
            vec![OpParam {
                name: "path",
                ty: Type::Path,
                required: true,
            }],
            vec![("content", Type::String), ("size_bytes", Type::Integer)],
        ),
        "fs.write_text" => (
            vec![
                OpParam {
                    name: "path",
                    ty: Type::Path,
                    required: true,
                },
                OpParam {
                    name: "content",
                    ty: Type::String,
                    required: true,
                },
            ],
            vec![("path", Type::Path), ("bytes_written", Type::Integer)],
        ),
        "fs.sha256" => (
            vec![OpParam {
                name: "path",
                ty: Type::Path,
                required: true,
            }],
            vec![("sha256", Type::String)],
        ),
        "image.inspect" => (
            vec![OpParam {
                name: "path",
                ty: Type::Path,
                required: true,
            }],
            vec![
                ("path", Type::Path),
                ("width", Type::Integer),
                ("height", Type::Integer),
                ("format", Type::String),
                ("size_bytes", Type::Integer),
            ],
        ),
        "image.optimize" => (
            vec![
                OpParam {
                    name: "source",
                    ty: Type::Path,
                    required: true,
                },
                OpParam {
                    name: "dest_dir",
                    ty: Type::Path,
                    required: true,
                },
                OpParam {
                    name: "max_width",
                    ty: Type::Integer,
                    required: true,
                },
                OpParam {
                    name: "base_dir",
                    ty: Type::Path,
                    required: false,
                },
            ],
            vec![
                ("source", Type::Path),
                ("output", Type::Path),
                ("original_bytes", Type::Integer),
                ("optimized_bytes", Type::Integer),
                ("width", Type::Integer),
                ("height", Type::Integer),
            ],
        ),
        "image.validate" => (
            vec![OpParam {
                name: "path",
                ty: Type::Path,
                required: true,
            }],
            vec![
                ("path", Type::Path),
                ("valid", Type::Boolean),
                ("width", Type::Integer),
                ("height", Type::Integer),
                ("size_bytes", Type::Integer),
            ],
        ),
        _ => return None,
    };

    let outputs = out_fields
        .into_iter()
        .map(|(k, v)| (k.to_string(), field(v)))
        .collect();

    Some(OpSignature {
        name: match name {
            "fs.glob" => "fs.glob",
            "fs.stat" => "fs.stat",
            "fs.read_text" => "fs.read_text",
            "fs.write_text" => "fs.write_text",
            "fs.sha256" => "fs.sha256",
            "image.inspect" => "image.inspect",
            "image.optimize" => "image.optimize",
            "image.validate" => "image.validate",
            _ => unreachable!(),
        },
        inputs,
        outputs,
    })
}

impl OpSignature {
    pub fn output_object_type(&self) -> Type {
        obj_type(
            self.outputs
                .iter()
                .map(|(k, v)| (k.as_str(), v.ty.clone()))
                .collect(),
        )
    }
}

/// Validates a static glob pattern using `globset` so malformed patterns fail at `validate` time.
pub fn validate_glob_pattern(pattern: &str) -> Result<(), SkillError> {
    Glob::new(pattern)
        .map_err(|e| SkillError::Validation(format!("invalid glob pattern {pattern:?}: {e}")))?;
    Ok(())
}
