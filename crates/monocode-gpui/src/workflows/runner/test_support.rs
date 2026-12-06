//! Workflow builders the runner tests share with the Shell-driven `real` tests.
use monocode_core::mono::workflows::{
    model::Workflow, ordered::Json, parse::parse_workflow, validate::validate_workflow,
};
use serde_json::{Value, json};

pub(crate) const WF: &str = "wf-abcd1234";

pub(crate) fn trigger() -> Value {
    json!({"id": "start", "type": "manual"})
}

pub(crate) fn session(id: &str, output: Value, extra: Value) -> Value {
    let mut node = json!({
        "id": id, "type": "session", "project": "{{inputs.repo}}",
        "prompt": format!("Do {id}"), "checkout": "root", "output": output,
    });
    for (key, value) in extra.as_object().unwrap() {
        node[key] = value.clone();
    }
    node
}

pub(crate) fn edge(from: &str, to: &str) -> Value {
    json!({"from": from, "to": to})
}

pub(crate) fn workflow(nodes: Vec<Value>, edges: Vec<Value>) -> Workflow {
    workflow_with(
        nodes,
        edges,
        json!({"repo": "/code/app", "lib": "/code/lib"}),
    )
}

pub(crate) fn workflow_with(nodes: Vec<Value>, edges: Vec<Value>, values: Value) -> Workflow {
    let inputs = json!({"repo": {"type": "project"}, "lib": {"type": "project"}});
    let def = json!({
        "id": WF, "name": "Ship it", "inputs": inputs, "inputValues": values,
        "nodes": nodes, "edges": edges, "enabled": true, "createdAt": 0,
    });
    let built = parse_workflow(&Json::from(&def)).expect("a workflow");
    assert_eq!(validate_workflow(&built), vec![]);
    built
}

/// trigger -> dev -> report
pub(crate) fn simple(output: Value) -> Workflow {
    workflow(
        vec![trigger(), session("dev", output, json!({}))],
        vec![edge("start", "dev")],
    )
}
