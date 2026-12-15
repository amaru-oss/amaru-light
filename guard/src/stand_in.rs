//! A stand-in model for tests: a tiny ONNX graph and tokenizer that run in
//! the real ONNX Runtime, so a test can classify text without the real
//! model's download. Built only with the `stand-in` feature.
//!
//! The stand-in tokenizer makes each word one token: `attack` is 9, any
//! other word 4, and it wraps a text in `[CLS]` (1) and `[SEP]` (2). The
//! stand-in graph gives the logits `[6, max(input_ids)]`, so a window with
//! `attack` leans to injection (p = 0.95) and any other to benign (0.12).

use crate::{config::Config, download::files};
use anyhow::{Context, Result};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Protocol Buffers encoding, enough for a small ONNX model (as in
/// midnight-saci's `saci-julia` tests).
mod proto {
    #[allow(clippy::cast_possible_truncation)] // Varints keep 7 bits per byte on purpose.
    pub fn varint(mut value: u64, out: &mut Vec<u8>) {
        while value >= 0x80 {
            out.push((value as u8) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    pub fn number(field: u64, value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        varint(field << 3, &mut out);
        varint(value, &mut out);
        out
    }

    pub fn bytes(field: u64, value: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        varint((field << 3) | 2, &mut out);
        varint(value.len() as u64, &mut out);
        out.extend_from_slice(value);
        out
    }

    pub fn text(field: u64, value: &str) -> Vec<u8> {
        bytes(field, value.as_bytes())
    }
}

const FLOAT: u64 = 1;
const INT64: u64 = 7;
const ATTRIBUTE_INT: u64 = 2;

fn value_info(name: &str, elem_type: u64, dims: &[&str]) -> Vec<u8> {
    let shape: Vec<u8> = dims
        .iter()
        .flat_map(|dim| proto::bytes(1, &proto::text(2, dim)))
        .collect();
    let tensor = [proto::number(1, elem_type), proto::bytes(2, &shape)].concat();
    [
        proto::text(1, name),
        proto::bytes(2, &proto::bytes(1, &tensor)),
    ]
    .concat()
}

fn int_attribute(name: &str, value: u64) -> Vec<u8> {
    [
        proto::text(1, name),
        proto::number(3, value),
        proto::number(20, ATTRIBUTE_INT),
    ]
    .concat()
}

fn node(op: &str, inputs: &[&str], output: &str, attributes: &[Vec<u8>]) -> Vec<u8> {
    let mut node: Vec<u8> = inputs.iter().flat_map(|i| proto::text(1, i)).collect();
    node.extend(proto::text(2, output));
    node.extend(proto::text(3, output));
    node.extend(proto::text(4, op));
    for attribute in attributes {
        node.extend(proto::bytes(5, attribute));
    }
    node
}

/// The stand-in graph:
/// `logits = Concat([[6.0]], Cast(ReduceMax(input_ids), FLOAT), axis = 1)`.
#[allow(clippy::too_many_lines)] // One protobuf message after another.
pub fn model() -> Vec<u8> {
    let six = [
        proto::number(1, 1),
        proto::number(1, 1),
        proto::number(2, FLOAT),
        proto::text(8, "six"),
        proto::bytes(9, &6.0_f32.to_le_bytes()),
    ]
    .concat();
    let nodes = [
        node("ReduceMax", &["input_ids"], "max", &[]),
        node("Cast", &["max"], "max_float", &[int_attribute("to", FLOAT)]),
        node(
            "Concat",
            &["six", "max_float"],
            "logits",
            &[int_attribute("axis", 1)],
        ),
    ];
    let mut graph: Vec<u8> = nodes.iter().flat_map(|n| proto::bytes(1, n)).collect();
    graph.extend(proto::text(2, "stand-in"));
    graph.extend(proto::bytes(5, &six));
    for name in ["input_ids", "attention_mask"] {
        graph.extend(proto::bytes(
            11,
            &value_info(name, INT64, &["batch", "tokens"]),
        ));
    }
    graph.extend(proto::bytes(
        12,
        &value_info("logits", FLOAT, &["batch", "classes"]),
    ));
    [
        proto::number(1, 8), // IR version
        proto::bytes(7, &graph),
        proto::bytes(8, &[proto::text(1, ""), proto::number(2, 18)].concat()),
    ]
    .concat()
}

/// The stand-in `tokenizer.json`.
pub fn tokenizer() -> String {
    let special = |name: &str| json!({"SpecialToken": {"id": name, "type_id": 0}});
    let template =
        json!([special("[CLS]"), {"Sequence": {"id": "A", "type_id": 0}}, special("[SEP]")]);
    json!({
        "version": "1.0", "truncation": null, "padding": null, "added_tokens": [],
        "normalizer": null, "pre_tokenizer": {"type": "Whitespace"},
        "post_processor": {
            "type": "TemplateProcessing", "single": template, "pair": template,
            "special_tokens": {
                "[CLS]": {"id": "[CLS]", "ids": [1], "tokens": ["[CLS]"]},
                "[SEP]": {"id": "[SEP]", "ids": [2], "tokens": ["[SEP]"]}
            }
        },
        "decoder": null,
        "model": {"type": "WordLevel", "unk_token": "[UNK]",
                  "vocab": {"[CLS]": 1, "[SEP]": 2, "[UNK]": 4, "attack": 9}}
    })
    .to_string()
}

/// Write `guard.yaml` in `dir`, a settings file whose model is the stand-in,
/// cached in `dir` so that nothing is downloaded, with windows of `window`
/// tokens. Gives back the settings file's path.
pub fn install(dir: &Path, window: usize) -> Result<PathBuf> {
    let hash = "0".repeat(64);
    let text = format!(
        "model: stand-in\ncache_dir: {}\nwindow_tokens: {window}\noverlap_tokens: 2\nthreads: 1\n\
         endpoint: http://127.0.0.1:9\n\
         source: {{repository: test/stand-in, revision: r1, model_file: model.onnx, \
         model_sha256: {hash}, tokenizer_file: tokenizer.json, tokenizer_sha256: {hash}}}\n",
        dir.display()
    );
    let path = dir.join("guard.yaml");
    std::fs::write(&path, text).with_context(|| format!("cannot write {}", path.display()))?;
    let config = Config::load(Some(&path))?;
    let local = files(&config.model_dir()?, &config.source()?);
    if let Some(parent) = local.model.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&local.model, model())?;
    std::fs::write(&local.tokenizer, tokenizer())?;
    Ok(path)
}
