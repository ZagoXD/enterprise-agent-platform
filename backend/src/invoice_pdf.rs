use chrono::NaiveDate;
use sqlx::PgPool;
use std::fmt::Write;

#[derive(sqlx::FromRow)]
pub struct Invoice {
    branch_id: String,
    document: String,
    series: String,
    issued_on: NaiveDate,
    customer_name: String,
    total_cents: i64,
}

pub async fn find(
    pool: &PgPool,
    branch: &str,
    document: &str,
    series: &str,
    issued_on: NaiveDate,
) -> Result<Option<Invoice>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '3s'")
        .execute(&mut *tx)
        .await?;
    let mut rows = sqlx::query_as(
        "SELECT branch_id,document,series,issued_on,customer_name,total_cents FROM data_app.invoices
         WHERE branch_id=$1 AND document=$2 AND series=$3 AND issued_on=$4 AND status='issued' LIMIT 2",
    ).bind(branch).bind(document).bind(series).bind(issued_on).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(if rows.len() == 1 { rows.pop() } else { None })
}

pub fn render(invoice: &Invoice) -> Vec<u8> {
    let mut page = String::from("0.10 0.19 0.33 rg 0 690 595 152 re f\n");
    let mut text = |x: i32, y: i32, size: i32, color: &str, value: &str| {
        let mut hex = String::new();
        for character in value.chars().take(105) {
            let byte = match character {
                ' '..='~' | '\u{00a0}'..='ÿ' => character as u8,
                _ => b' ',
            };
            write!(hex, "{byte:02X}").unwrap();
        }
        writeln!(
            page,
            "BT /F1 {size} Tf {color} rg 1 0 0 1 {x} {y} Tm <{hex}> Tj ET"
        )
        .unwrap();
    };
    text(
        48,
        782,
        13,
        "0.81 0.87 0.96",
        "SANDBOX OKUBO | DEMONSTRAÇÃO",
    );
    text(48, 736, 27, "1 1 1", "Nota fiscal simulada");
    text(
        48,
        704,
        12,
        "1 1 1",
        "Extrato do espelho · Sem valor fiscal",
    );
    text(
        48,
        645,
        16,
        "0.10 0.19 0.33",
        &format!("Nota {}", invoice.document),
    );
    text(
        48,
        607,
        13,
        "0.21 0.29 0.40",
        &format!(
            "Filial: {}     Série: {}",
            invoice.branch_id, invoice.series
        ),
    );
    text(
        48,
        578,
        13,
        "0.21 0.29 0.40",
        &format!("Emissão: {}", invoice.issued_on.format("%d/%m/%Y")),
    );
    text(48, 549, 13, "0.21 0.29 0.40", "Destinatário simulado:");
    text(
        48,
        527,
        12,
        "0.21 0.29 0.40",
        &invoice.customer_name.chars().take(75).collect::<String>(),
    );
    let total = invoice.total_cents.unsigned_abs();
    text(
        48,
        482,
        16,
        "0.10 0.19 0.33",
        &format!(
            "Valor bruto: R$ {}{},{:02}",
            if invoice.total_cents < 0 { "-" } else { "" },
            total / 100,
            total % 100
        ),
    );
    text(
        48,
        86,
        10,
        "0.21 0.29 0.40",
        "Gerado de dados sintéticos. Para envio fiscal, use o DANFE oficial autorizado.",
    );

    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        format!("<< /Length {} >>\nstream\n{page}endstream", page.len()),
    ];
    let mut output = String::from("%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(output.len());
        writeln!(output, "{} 0 obj\n{object}\nendobj", index + 1).unwrap();
    }
    let xref = output.len();
    writeln!(output, "xref\n0 {}\n0000000000 65535 f ", offsets.len() + 1).unwrap();
    for offset in offsets {
        writeln!(output, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        output,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
        objects.len() + 1
    )
    .unwrap();
    output.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires a seeded read-only mirror via MCP_TEST_DATABASE_URL"]
    async fn resolves_only_the_exact_issued_invoice() {
        let pool = PgPool::connect(&std::env::var("MCP_TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        let (branch, document, series, issued): (String, String, String, NaiveDate) = sqlx::query_as(
            "SELECT branch_id,document,series,issued_on FROM data_app.invoices WHERE status='issued' ORDER BY issued_on DESC LIMIT 1"
        ).fetch_one(&pool).await.unwrap();
        let invoice = find(&pool, &branch, &document, &series, issued)
            .await
            .unwrap()
            .unwrap();
        let pdf = render(&invoice);
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let (branch, document, series, issued): (String, String, String, NaiveDate) = sqlx::query_as(
            "SELECT branch_id,document,series,issued_on FROM data_app.invoices WHERE status='cancelled' ORDER BY issued_on DESC LIMIT 1"
        ).fetch_one(&pool).await.unwrap();
        assert!(
            find(&pool, &branch, &document, &series, issued)
                .await
                .unwrap()
                .is_none()
        );
    }
}
