use serde_json::Value;
use std::{env, fs, path::PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub name: String,
    pub alias: Option<String>,
    pub windows: usize,
    pub current: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desktop {
    pub spaces: Vec<Workspace>,
    pub title: String,
    pub vertical: bool,
    pub paused: bool,
}

pub fn configured() -> Vec<Workspace> {
    let path = env::var_os("GLAZEWM_CONFIG_PATH")
        .map(PathBuf::from)
        .or_else(|| {
            Some(PathBuf::from(env::var_os("USERPROFILE")?).join(".glzr/glazewm/config.yaml"))
        });
    path.and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| parse_config(&s))
        .unwrap_or_default()
}

fn parse_config(text: &str) -> Option<Vec<Workspace>> {
    let config: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).ok()?;
    Some(
        config["workspaces"]
            .as_sequence()?
            .iter()
            .filter_map(|item| {
                let name = &item["name"];
                let name = name
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| name.as_u64().map(|n| n.to_string()))?;
                Some(Workspace {
                    name,
                    alias: item["display_name"].as_str().map(str::to_owned),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

// 分屏容器可能嵌套。非焦点显示器使用最近获得焦点的子窗口。
fn inspect(node: &Value) -> (usize, &str) {
    if node["type"] == "window" {
        let title = node["title"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| node["processName"].as_str())
            .unwrap_or_default();
        return (1, title);
    }
    let mut count = 0;
    let mut title = "";
    let mut priority = 0;
    let recent = node["childFocusOrder"][0].as_str();
    for child in node["children"].as_array().into_iter().flatten() {
        let (n, label) = inspect(child);
        count += n;
        let rank = if child["hasFocus"] == true {
            3
        } else if recent.is_some() && child["id"].as_str() == recent {
            2
        } else {
            1
        };
        if rank > priority && !label.is_empty() {
            title = label;
            priority = rank;
        }
    }
    (count, title)
}

impl Desktop {
    pub fn from_monitors(data: &Value, config: &[Workspace], paused: bool) -> Option<Self> {
        let monitors = data["monitors"].as_array()?;
        let primary = monitors
            .iter()
            .position(|m| m["x"] == 0 && m["y"] == 0)
            .unwrap_or(0);
        let mut desktop = Self {
            spaces: config.to_vec(),
            paused,
            ..Self::default()
        };
        for (i, monitor) in monitors.iter().enumerate() {
            for ws in monitor["children"].as_array()? {
                if ws["type"] != "workspace" {
                    continue;
                }
                let name = ws["name"].as_str()?;
                let (windows, title) = inspect(ws);
                let current = i == primary && ws["isDisplayed"] == true;
                if current {
                    desktop.title = title.replace(['\r', '\n'], " ");
                    desktop.vertical = ws["tilingDirection"] == "vertical";
                }
                let spaces = &mut desktop.spaces;
                let index = spaces
                    .iter()
                    .position(|s| s.name == name)
                    .unwrap_or_else(|| {
                        spaces.push(Workspace {
                            name: name.into(),
                            ..Default::default()
                        });
                        spaces.len() - 1
                    });
                let space = &mut spaces[index];
                space.windows = windows;
                space.current = current;
                if let Some(alias) = ws["displayName"].as_str() {
                    space.alias = Some(alias.into());
                }
            }
        }
        Some(desktop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_empty_spaces_in_config_order_and_selects_primary() {
        let config = parse_config(
            "workspaces:\n  - name: '1'\n    display_name: Browser\n  - name: '3'\n  - name: '-'",
        )
        .unwrap();
        let data = json!({"monitors":[
            {"x":-1920,"y":0,"children":[{"type":"workspace","name":"-","isDisplayed":true,"hasFocus":true}]},
            {"x":0,"y":0,"children":[{"type":"workspace","name":"3","isDisplayed":true,
                "tilingDirection":"vertical","children":[{"type":"split","children":[
                    {"type":"window","title":"A","id":"a"},{"type":"window","title":"B","id":"b","hasFocus":true}
                ]}]}]}
        ]});
        let desk = Desktop::from_monitors(&data, &config, false).unwrap();
        assert_eq!(desk.spaces.len(), 3);
        assert_eq!(desk.spaces[0].alias.as_deref(), Some("Browser"));
        assert_eq!(desk.spaces[0].windows, 0);
        assert!(desk.spaces[1].current && !desk.spaces[2].current);
        assert_eq!(desk.spaces[1].windows, 2);
        assert_eq!(desk.title, "B");
        assert!(desk.vertical);
    }

    #[test]
    fn uses_live_spaces_without_config() {
        let data = json!({"monitors":[{"children":[{"type":"workspace","name":"dev","isDisplayed":true,"children":[]}]}]});
        let desk = Desktop::from_monitors(&data, &[], true).unwrap();
        assert_eq!(desk.spaces[0].name, "dev");
        assert!(desk.spaces[0].current && desk.paused);
    }
}
