use serde_json::{Value, json};

fn object(properties: Value) -> Value {
    let required: Vec<_> = properties.as_object().expect("properties").keys().collect();
    json!({"type":"object","properties":properties,"required":required})
}

fn artifact() -> Value {
    let encoded = |encoding, limit| {
        object(json!({
            "encoding":{"const":encoding},
            "units":{"type":"array","items":{"type":"integer","minimum":0,"maximum":limit}}
        }))
    };
    json!({"oneOf":[
        {"type":"string"},
        encoded("unix-bytes", u8::MAX as u16),
        encoded("windows-wide", u16::MAX)
    ]})
}

fn inspection_page() -> Value {
    let properties = json!({
        "revision":{"type":"integer","minimum":0},
        "view":{"type":"string"},
        "total":{"type":"integer","minimum":0},
        "schema_version":{"const":super::TOOL_RESPONSE_VERSION},
        "next_cursor":{"type":["string","null"]}
    });
    let mut inline = properties.clone();
    inline["transport"] = json!({"const":"inline"});
    inline["rows"] = json!({"type":"array"});
    let mut artifact_page = properties;
    artifact_page["transport"] = json!({"const":"file"});
    artifact_page["report"] = artifact();
    artifact_page["serialized_bytes"] = json!({"type":"integer","minimum":0});
    json!({"anyOf":[object(inline),object(artifact_page)]})
}

pub(super) fn shapes(name: &str) -> Value {
    let revision = json!({"type":"integer","minimum":0});
    let count = json!({"type":"integer","minimum":0});
    match name {
        "apply" => json!({
            "commit":object(json!({"revision":revision})),
            "dry_run":object(json!({
                "candidate_revision":revision,"affected_components":{"type":"object"},
                "revision":revision,"dry_run":{"const":true},"changed":{"type":"boolean"},
                "fingerprint":{"type":"string","pattern":"^[a-f0-9]{64}$"},
                "erc":{"type":"object"},"drc":{"type":"object"},"copper":{"type":"object"},
                "ratsnest":{"type":"object"},"placement":{"type":"object"},"stale_routes":{"type":"object"}
            }))
        }),
        "inspect" => json!({
            "board":object(json!({
                "revision":revision,"ok":{"type":"boolean"},"issue_count":count,"report":artifact(),
                "components":count,"nets":count,"tracks":count,"vias":count
            })),
            "components":inspection_page(),
            "drc_findings":inspection_page(),
            "help":object(json!({"topic":{"type":"string"},"help":{"type":"object"}})),
            "operations":object(json!({"history_limit":count,"operations":{"type":"array"}})),
            "capability_diff":object(json!({"schema_version":count,"added":{"type":"array"},
                "retired":{"type":"array"},"changed":{"type":"array"}}))
        }),
        "find" => json!({
            "query":object(json!({"parts":{"type":"array"}})),
            "queries":object(json!({"results":{"type":"array"}}))
        }),
        "import" => json!({
            "commit":object(json!({"revision":revision})),
            "preview":{"anyOf":[
                object(json!({"revision":revision,"ready":{"type":"boolean"},"preview":{"type":"object"}})),
                object(json!({"revision":revision,"ready":{"type":"boolean"},"report":artifact()}))
            ]}
        }),
        "export" => json!({
            "preview":object(json!({"revision":revision,"native":artifact(),"png":artifact()})),
            "svg":object(json!({"revision":revision,"svg":artifact()})),
            "glb":object(json!({"revision":revision,"glb":artifact(),"report":artifact()})),
            "fab":object(json!({
                "revision":revision,"zip":artifact(),"check_status":{"type":"string"},"issue_count":count
            }))
        }),
        "tx" => json!({
            "status":object(json!({"revision":revision,"checkpoints":{"type":"object"}})),
            "format":object(json!({
                "revision":revision,"format":count,"minimum_format":count,"features":{"type":"array"}
            })),
            "compatibility_preview":object(json!({
                "source_format":count,"supported_format_range":{"type":"array","items":count,"minItems":2,"maxItems":2},
                "compatible":{"type":"boolean"},"format_gap":count,"reader_version":{"type":"string"},
                "guidance":{"type":"string"},"creates_output":{"const":false}
            }))
        }),
        "project/open" => json!({
            "open":object(json!({
                "project":artifact(),"revision":revision,"source":object(json!({
                    "revision":revision,"parent":{"type":["integer","null"],"minimum":0},
                    "snapshot_id":{"type":"string","pattern":"^[a-f0-9]{64}$"}
                }))
            }))
        }),
        "viewer" => json!({
            "start":object(json!({"running":{"const":true},"url":{"type":"string"},"revision":revision})),
            "stop":object(json!({"running":{"const":false},"stopped":{"type":"boolean"}}))
        }),
        "library" => json!({
            "unused_revisions":object(json!({
                "revision":revision,"unused":{"type":"array"},"retained_by_history":{"type":"array"}
            }))
        }),
        _ => unreachable!("unregistered response shapes for {name}"),
    }
}
