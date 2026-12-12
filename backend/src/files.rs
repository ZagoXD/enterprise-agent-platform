use crate::{ApiError, ApiResult, App, auth::Session, bad, chat, config, forbidden, missing};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    io::{Cursor, Read},
    path::PathBuf,
};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

const MAX_UPLOAD: usize = 2 * 1024 * 1024;
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/files", get(list).post(upload))
        .route("/api/files/{id}", get(download).delete(remove))
        .route("/api/exports/purchases", get(export))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
}

#[derive(Deserialize)]
struct Scope {
    area: String,
}

async fn list(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(query): Query<Scope>,
) -> ApiResult<Json<Value>> {
    session.user.area(&query.area)?;
    let files: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'name',name,'size',size,'date',created_at)
        FROM local_files WHERE area=$1 AND (user_id=$2 OR $3) ORDER BY created_at DESC LIMIT 100",
    )
    .bind(query.area)
    .bind(session.user.id)
    .bind(session.user.admin())
    .fetch_all(&app.db)
    .await?;
    Ok(Json(json!({"files":files})))
}

struct StorageService {
    root: PathBuf,
}

impl StorageService {
    fn local() -> Self {
        Self {
            root: PathBuf::from(config("STORAGE_ROOT", "/data/uploads")),
        }
    }
    fn file(&self, id: Uuid) -> PathBuf {
        self.root.join(id.to_string())
    }
    async fn write(&self, id: Uuid, data: &[u8]) -> std::io::Result<()> {
        let target = self.file(id);
        let mut output = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&target)
            .await?;
        if let Err(error) = output.write_all(data).await {
            let _ = tokio::fs::remove_file(target).await;
            return Err(error);
        }
        Ok(())
    }
    async fn read(&self, id: Uuid) -> std::io::Result<Vec<u8>> {
        let path = self.file(id);
        let metadata = tokio::fs::symlink_metadata(&path).await?;
        if !metadata.is_file() || metadata.len() > MAX_UPLOAD as u64 {
            return Err(std::io::Error::other("Objeto de armazenamento inválido"));
        }
        tokio::fs::read(path).await
    }
    async fn remove(&self, id: Uuid) -> std::io::Result<()> {
        tokio::fs::remove_file(self.file(id)).await
    }
}

async fn upload(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(query): Query<Scope>,
    headers: HeaderMap,
    bytes: Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    session.user.area(&query.area)?;
    if session.user.role == "employee" {
        return Err(forbidden());
    }
    let name = headers
        .get("x-filename")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            value.len() <= 180 && !value.is_empty() && !value.contains(['/', '\\', '\r', '\n'])
        })
        .ok_or_else(|| bad("Informe um nome de arquivo válido."))?;
    let header_mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("");
    let data = bytes.to_vec();
    let suffix = name.to_lowercase();
    let mime = tokio::task::spawn_blocking(move || validate(&suffix, &data))
        .await
        .map_err(|_| bad("O arquivo não pôde ser validado."))??;
    if ![
        "",
        "application/octet-stream",
        "application/vnd.ms-excel",
        mime,
    ]
    .contains(&header_mime)
    {
        return Err(bad("O tipo de conteúdo não corresponde ao arquivo."));
    }
    let mut tx = app.db.begin().await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(session.user.id)
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM local_files WHERE user_id=$1")
        .bind(session.user.id)
        .fetch_one(&mut *tx)
        .await?;
    if count >= 30 {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Limite de 30 arquivos por conta.",
        ));
    }
    let id = Uuid::new_v4();
    let storage = StorageService::local();
    storage
        .write(id, &bytes)
        .await
        .map_err(|_| storage_error())?;
    let saved = sqlx::query(
        "INSERT INTO local_files(id,user_id,area,name,mime,size) VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(session.user.id)
    .bind(&query.area)
    .bind(name)
    .bind(mime)
    .bind(bytes.len() as i32)
    .execute(&mut *tx)
    .await;
    if let Err(error) = saved {
        let _ = storage.remove(id).await;
        return Err(error.into());
    }
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"id":id,"name":name,"size":bytes.len()})),
    ))
}

fn storage_error() -> ApiError {
    ApiError(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Falha no armazenamento privado.",
    )
}

async fn record(app: &App, session: &Session, id: Uuid) -> ApiResult<(String, String)> {
    let row = sqlx::query("SELECT name,mime,area,user_id FROM local_files WHERE id=$1")
        .bind(id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(missing)?;
    let owner: Uuid = row.get("user_id");
    let area: String = row.get("area");
    if (!session.user.admin() && owner != session.user.id) || session.user.area(&area).is_err() {
        return Err(missing());
    }
    Ok((row.get("name"), row.get("mime")))
}

pub(crate) fn attachment(name: &str, mime: &str, bytes: Vec<u8>) -> Response {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    let disposition = format!("attachment; filename=\"{safe}\"");
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).expect("sanitized filename"),
    );
    response
}

async fn download(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> ApiResult<Response> {
    let (name, mime) = record(&app, &session, id).await?;
    let bytes = StorageService::local()
        .read(id)
        .await
        .map_err(|_| storage_error())?;
    Ok(attachment(&name, &mime, bytes))
}

async fn remove(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    record(&app, &session, id).await?;
    sqlx::query("DELETE FROM local_files WHERE id=$1")
        .bind(id)
        .execute(&app.db)
        .await?;
    match StorageService::local().remove(id).await {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(%id,%error,"objeto de upload removido do catálogo");
            return Err(storage_error());
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

fn validate(name: &str, bytes: &[u8]) -> ApiResult<&'static str> {
    if bytes.is_empty() || bytes.len() > MAX_UPLOAD {
        return Err(bad("Envie um arquivo de até 2 MiB."));
    }
    let invalid = || bad("Envie um CSV UTF-8 ou XLSX válido, dentro dos limites do sandbox.");
    if name.ends_with(".csv") {
        if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
            return Err(invalid());
        }
        let separator = bytes
            .split(|b| *b == b'\n')
            .next()
            .map_or(b',', |line| if line.contains(&b';') { b';' } else { b',' });
        let mut csv = csv::ReaderBuilder::new()
            .delimiter(separator)
            .has_headers(false)
            .from_reader(bytes);
        for (index, row) in csv.records().enumerate() {
            let row = row.map_err(|_| invalid())?;
            if index >= 20_000 || row.len() > 80 || row.iter().any(|cell| cell.len() > 32_768) {
                return Err(invalid());
            }
        }
        return Ok("text/csv");
    }
    if !name.ends_with(".xlsx") || !bytes.starts_with(b"PK\x03\x04") {
        return Err(invalid());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if zip.len() > 400 {
        return Err(invalid());
    }
    let mut size = 0u64;
    let mut workbook = false;
    let mut types = false;
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(|_| invalid())?;
        let path = file.name().to_ascii_lowercase();
        size = size.saturating_add(file.size());
        if file.enclosed_name().is_none()
            || file.is_symlink()
            || size > 8 * 1024 * 1024
            || path.contains("vbaproject")
            || path.contains("externallink")
            || path.contains("oleobject")
            || path.contains("embeddings")
        {
            return Err(invalid());
        }
        if path == "xl/workbook.xml" {
            workbook = true;
        }
        if path == "[content_types].xml" {
            types = true;
        }
        if path.ends_with(".xml") || path.ends_with(".rels") {
            let mut xml = String::new();
            (&mut file)
                .take(8 * 1024 * 1024 + 1)
                .read_to_string(&mut xml)
                .map_err(|_| invalid())?;
            let normalized = xml.to_ascii_lowercase();
            if normalized.len() > 8 * 1024 * 1024
                || normalized.contains("<!doctype")
                || normalized.contains("macroenabled")
                || normalized.contains("targetmode=\"external\"")
                || normalized.matches("<row ").count() > 20_000
                || normalized.matches("<c ").count() > 400_000
            {
                return Err(invalid());
            }
        }
    }
    if !workbook || !types {
        return Err(invalid());
    }
    Ok(XLSX)
}

#[derive(Deserialize)]
struct PurchaseQuery {
    branch_id: String,
    date_from: String,
    date_to: String,
}

async fn export(
    State(app): State<App>,
    Extension(session): Extension<Session>,
    Query(query): Query<PurchaseQuery>,
) -> ApiResult<Response> {
    session.user.area("compras")?;
    let mut rows = Vec::new();
    for page in 1..=21 {
        let data=chat::tool_call(&app,&session.user,"compras","list_purchase_orders",
            json!({"branch_id":query.branch_id,"date_from":query.date_from,"date_to":query.date_to,"page":page,"limit":100})).await?;
        let items = data["items"]
            .as_array()
            .ok_or_else(|| bad("O catálogo devolveu um formato inválido."))?;
        rows.extend(items.iter().cloned());
        if items.len() < 100 {
            break;
        }
        if page == 21 {
            return Err(bad(
                "Reduza o período para exportar no máximo 2.000 pedidos.",
            ));
        }
    }
    let bytes = tokio::task::spawn_blocking(move || xlsx(rows))
        .await
        .map_err(|_| storage_error())?
        .map_err(|_| storage_error())?;
    Ok(attachment("pedidos.xlsx", XLSX, bytes))
}

fn xlsx(rows: Vec<Value>) -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("Pedidos")?;
    let headings = [
        "Filial",
        "Pedido",
        "Data",
        "Fornecedor",
        "Produto",
        "Quantidade",
        "Valor em centavos",
    ];
    for (col, text) in headings.into_iter().enumerate() {
        sheet.write_string(0, col as u16, text)?;
    }
    for (index, item) in rows.iter().enumerate() {
        for (col, key) in [
            "branch_id",
            "order_number",
            "ordered_on",
            "supplier_name",
            "product_code",
            "quantity",
        ]
        .into_iter()
        .enumerate()
        {
            let value = &item[key];
            if let Some(value) = value.as_str() {
                sheet.write_string((index + 1) as u32, col as u16, value)?;
            } else if value.is_number() {
                sheet.write_string((index + 1) as u32, col as u16, value.to_string())?;
            }
        }
        if let Some(amount) = item["total_cents"].as_i64() {
            sheet.write_number((index + 1) as u32, 6, amount as f64)?;
        }
    }
    workbook.save_to_buffer()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_export_and_rejects_non_spreadsheets() {
        let bytes = xlsx(vec![
            json!({"branch_id":"01","supplier_name":"=2+2","total_cents":123}),
        ])
        .unwrap();
        assert_eq!(validate("test.xlsx", &bytes).ok(), Some(XLSX));
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(!xml.contains("<f>"));
        assert!(validate("test.xlsx", b"not a spreadsheet").is_err());
        assert!(validate("test.csv", b"a\x00c").is_err());
    }
}
