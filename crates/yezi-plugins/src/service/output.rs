use super::*;
use std::collections::HashSet;

fn option_text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control))
}

pub(super) fn options(value: &Value, api: u32) -> Result<()> {
    let mut seen = HashSet::new();
    for row in value.as_array().ok_or(Error::Protocol)? {
        if api == 1 {
            row.as_str()
                .filter(|v| !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control))
                .ok_or(Error::Protocol)?;
        } else {
            let value = option_text(&row["value"]).ok_or(Error::Protocol)?;
            if !seen.insert(value)
                || option_text(&row["label"]).is_none()
                || row.as_object().is_none_or(|r| r.len() != 2)
            {
                return Err(Error::Protocol);
            }
        }
    }
    Ok(())
}

pub(super) fn validate(
    value: &mut Value,
    manifest: &Manifest,
    permit: &Permit,
    policy: &Policy,
    selection: &[SelectionRow],
) -> Result<()> {
    let cmd = manifest
        .commands
        .iter()
        .find(|c| c.id == permit.binding.command)
        .ok_or(Error::Denied)?;
    let actual = match value["type"].as_str() {
        Some("table") if cmd.result == Some(ResultType::Table) => {
            return table(value, selection, policy)
        }
        Some("text") => ResultType::Text,
        Some("markdown") => ResultType::Markdown,
        _ => return Err(Error::Protocol),
    };
    if cmd.result.is_some_and(|expected| expected != actual)
        || !value["content"].is_string()
        || value.as_object().is_none_or(|v| v.len() != 2)
    {
        return Err(Error::Protocol);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    r#type: ResultType,
    columns: Vec<Column>,
    rows: Vec<Row>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Column {
    key: String,
    title: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    r#ref: String,
    cells: Map<String, Option<String>>,
}

fn table(value: &mut Value, selection: &[SelectionRow], p: &Policy) -> Result<()> {
    let table: Table = serde_json::from_value(value.take()).map_err(|_| Error::Protocol)?;
    if table.r#type != ResultType::Table
        || table.rows.len() != selection.len()
        || selection.is_empty()
        || !(1..=p.table_columns).contains(&table.columns.len())
    {
        return Err(Error::Protocol);
    }
    let mut keys = HashSet::new();
    let mut titles = HashSet::new();
    for c in &table.columns {
        if !key(&c.key)
            || matches!(
                c.key.as_str(),
                "ref" | "name" | "id" | "action" | "actions" | "detail" | "url"
            )
            || !keys.insert(c.key.as_str())
            || !titles.insert(c.title.trim())
            || c.title.trim().is_empty()
            || c.title.chars().any(char::is_control)
            || c.title.len() > p.table_title_bytes
        {
            return Err(Error::Protocol);
        }
    }
    let mut indexed = Map::new();
    for row in table.rows {
        if row.cells.len() != keys.len()
            || row.cells.keys().any(|k| !keys.contains(k.as_str()))
            || row
                .cells
                .values()
                .flatten()
                .any(|s| s.len() > p.table_cell_bytes)
            || indexed.insert(row.r#ref, row.cells).is_some()
        {
            return Err(Error::Protocol);
        }
    }
    let mut rows = Vec::new();
    for item in selection {
        let cells = indexed.remove(&item.reference).ok_or(Error::Protocol)?;
        rows.push(json!({"ref":item.reference, "name":item.name,"cells":cells}));
    }
    *value = json!({"type":"table","columns":table.columns,"rows":rows});
    Ok(())
}
