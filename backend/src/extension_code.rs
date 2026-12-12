use rquickjs::{Context, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub const COMPONENTS: &str = include_str!("../../skills/extension-components.js");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub files: Vec<SourceFile>,
    pub upload_label: Option<String>,
    pub sample_csv: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFile {
    name: String,
    source: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    title: String,
    text: Option<String>,
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<Button>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Button {
    id: String,
    label: String,
}

impl Program {
    pub fn references(&self) -> Vec<Value> {
        self.files.iter().take(3).map(|file|
            serde_json::json!({"name":file.name,"excerpt":crate::memory_context::clipped(&file.source,900)})
        ).collect()
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let mut names = HashSet::new();
        if !(1..=6).contains(&self.files.len())
            || self
                .files
                .iter()
                .map(|file| file.source.len())
                .sum::<usize>()
                > 24_000
            || self
                .upload_label
                .as_deref()
                .is_some_and(|label| !short_text(label, 80))
            || self.upload_label.is_some() != self.sample_csv.is_some()
            || self
                .sample_csv
                .as_ref()
                .is_some_and(|sample| sample.len() > 4096)
            || self.files.iter().any(|file| {
                file.name.len() > 64
                    || file.source.trim().is_empty()
                    || !file.name.strip_suffix(".js").is_some_and(|name| {
                        !name.is_empty()
                            && name
                                .bytes()
                                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                    })
                    || !names.insert(&file.name)
            })
        {
            return Err("Os arquivos da extensão ou o rótulo do upload são inválidos");
        }
        if let Some(sample) = self.sample_csv.as_deref()
            && csv_rows(Some(sample))?.is_empty()
        {
            return Err("Inclua uma linha sintética para testar o upload");
        }
        Ok(())
    }

    pub fn view(&self, input: Value) -> Result<Vec<Section>, &'static str> {
        self.validate()?;
        let runtime = Runtime::new().map_err(|_| "Falha ao inicializar a extensão")?;
        runtime.set_memory_limit(16 * 1024 * 1024);
        runtime.set_max_stack_size(256 * 1024);
        let started = Instant::now();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            started.elapsed() >= Duration::from_millis(180)
        })));
        let context = Context::full(&runtime).map_err(|_| "Falha ao inicializar a extensão")?;
        let source = self
            .files
            .iter()
            .map(|file| file.source.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let script = format!(
            "(() => {{ 'use strict'; {COMPONENTS}\n{source}\nreturn JSON.stringify(render(__input, ui)); }})()"
        );
        let output = context
            .with(|ctx| {
                ctx.globals()
                    .set("__input", ctx.json_parse(input.to_string())?)?;
                ctx.eval::<String, _>(script)
            })
            .map_err(|_| "O código da tela falhou ou excedeu o tempo de execução")?;
        if output.len() > 750_000 {
            return Err("A tela retornou dados demais");
        }
        let sections: Vec<Section> =
            serde_json::from_str(&output).map_err(|_| "A tela retornou componentes inválidos")?;
        let mut action_ids = HashSet::new();
        if !(1..=10).contains(&sections.len())
            || sections.iter().any(|section| {
                !short_text(&section.title, 160)
                    || section.text.as_ref().is_some_and(|text| text.len() > 1600)
                    || section.columns.len() > 14
                    || section.rows.len() > 500
                    || section.buttons.len() > 6
                    || section.buttons.iter().any(|button| {
                        !short_text(&button.label, 80)
                            || !short_text(&button.id, 40)
                            || !button
                                .id
                                .bytes()
                                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                            || !action_ids.insert(&button.id)
                    })
                    || section
                        .columns
                        .iter()
                        .any(|column| !short_text(column, 120))
                    || section.rows.iter().any(|row| {
                        row.len() != section.columns.len()
                            || row.iter().any(|cell| cell.len() > 600)
                    })
            })
        {
            return Err("A tela excedeu os limites dos componentes");
        }
        Ok(sections)
    }
}

impl Section {
    pub fn has_table(&self) -> bool {
        !self.columns.is_empty()
    }

    pub fn has_button(&self, id: &str) -> bool {
        self.buttons.iter().any(|button| button.id == id)
    }
}

fn short_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

pub fn csv_rows(input: Option<&str>) -> Result<Vec<Value>, &'static str> {
    let Some(input) = input else {
        return Ok(Vec::new());
    };
    if input.len() > 128 * 1024 || input.contains('\0') {
        return Err("Use um CSV de até 128 KiB.");
    }
    let first = input.lines().next().unwrap_or_default();
    let delim = if first.matches(';').count() > first.matches(',').count() {
        b';'
    } else {
        b','
    };
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delim)
        .trim(csv::Trim::All)
        .from_reader(input.as_bytes());
    let headers = reader
        .headers()
        .map_err(|_| "O cabeçalho do CSV é inválido.")?
        .clone();
    let mut seen = HashSet::new();
    if !(1..=20).contains(&headers.len())
        || headers
            .iter()
            .any(|field| !short_text(field, 100) || !seen.insert(field))
    {
        return Err("O CSV precisa ter um cabeçalho com nomes de colunas distintos.");
    }
    let mut rows = Vec::new();
    for row in reader.records() {
        let row = row.map_err(|_| "O CSV contém uma linha inválida.")?;
        if rows.len() == 500 || row.iter().any(|cell| cell.len() > 600) {
            return Err("Use até 500 linhas e campos de até 600 bytes.");
        }
        rows.push(Value::Object(
            headers
                .iter()
                .zip(row.iter())
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        ));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn program(source: &str) -> Program {
        Program {
            upload_label: Some("Planilha".into()),
            sample_csv: Some("nota;total\n73;100,00".into()),
            files: vec![SourceFile {
                name: "painel.js".into(),
                source: source.into(),
            }],
        }
    }

    #[test]
    fn executes_area_logic_and_has_no_host_io() {
        let source = "function render({upload}, ui) { return [ui.text('Resultado', upload[0].nota + ':' + typeof fetch + ':' + typeof require)]; }";
        let csv = csv_rows(Some("nota;total\n73;100,00")).unwrap();
        let view = program(source).view(json!({"upload":csv})).unwrap();
        assert_eq!(view[0].text.as_deref(), Some("73:undefined:undefined"));
        assert!(
            program("function render(){while(true){}}")
                .view(json!({}))
                .is_err()
        );
        assert!(csv_rows(Some("nota;nota\n1;2")).is_err());
    }
}
