\connect espelho_bi

BEGIN;

-- Recortes sintéticos dos aliases Protheus. Os campos mock_* explicitam convenções do laboratório.
CREATE TABLE IF NOT EXISTS fixture.sa3 (
    a3_filial text REFERENCES fixture.branches, a3_cod text, a3_nome text NOT NULL,
    a3_regiao text NOT NULL, PRIMARY KEY (a3_filial, a3_cod)
);
CREATE TABLE IF NOT EXISTS fixture.sa4 (
    a4_filial text REFERENCES fixture.branches, a4_cod text, a4_nome text NOT NULL,
    PRIMARY KEY (a4_filial, a4_cod)
);
CREATE TABLE IF NOT EXISTS fixture.sbm (
    bm_filial text REFERENCES fixture.branches, bm_grupo text, bm_desc text NOT NULL,
    PRIMARY KEY (bm_filial, bm_grupo)
);
CREATE TABLE IF NOT EXISTS fixture.sf4 (
    f4_filial text REFERENCES fixture.branches, f4_codigo text, f4_cf text NOT NULL,
    f4_texto text NOT NULL, PRIMARY KEY (f4_filial, f4_codigo)
);
CREATE TABLE IF NOT EXISTS fixture.se4 (
    e4_filial text REFERENCES fixture.branches, e4_codigo text, e4_descri text NOT NULL,
    mock_days integer NOT NULL, PRIMARY KEY (e4_filial, e4_codigo)
);
CREATE TABLE IF NOT EXISTS fixture.sed (
    ed_filial text REFERENCES fixture.branches, ed_codigo text, ed_descric text NOT NULL,
    PRIMARY KEY (ed_filial, ed_codigo)
);
CREATE TABLE IF NOT EXISTS fixture.ctt (
    ctt_filial text REFERENCES fixture.branches, ctt_custo text, ctt_desc01 text NOT NULL,
    PRIMARY KEY (ctt_filial, ctt_custo)
);
CREATE TABLE IF NOT EXISTS fixture.da1 (
    da1_filial text, da1_codtab text, da1_codpro text, da1_prcven numeric(14,2) NOT NULL,
    PRIMARY KEY (da1_filial, da1_codtab, da1_codpro),
    FOREIGN KEY (da1_filial, da1_codpro) REFERENCES fixture.sb1
);
CREATE TABLE IF NOT EXISTS fixture.sc1 (
    c1_filial text, c1_num text, c1_item integer, c1_produto text NOT NULL,
    c1_emissao date NOT NULL, c1_quant numeric(12,2) NOT NULL,
    PRIMARY KEY (c1_filial, c1_num, c1_item),
    FOREIGN KEY (c1_filial, c1_produto) REFERENCES fixture.sb1
);
CREATE TABLE IF NOT EXISTS fixture.sc8 (
    c8_filial text, c8_num text, c8_item integer, c8_fornece text, c8_loja text,
    c8_emissao date NOT NULL, c8_total numeric(14,2) NOT NULL,
    PRIMARY KEY (c8_filial, c8_num, c8_item, c8_fornece, c8_loja),
    FOREIGN KEY (c8_filial, c8_num, c8_item) REFERENCES fixture.sc1,
    FOREIGN KEY (c8_filial, c8_fornece, c8_loja) REFERENCES fixture.sa2
);
CREATE TABLE IF NOT EXISTS fixture.sf1 (
    f1_filial text REFERENCES fixture.branches, f1_doc text, f1_serie text,
    f1_fornece text, f1_loja text, f1_emissao date NOT NULL, f1_valbrut numeric(14,2) NOT NULL,
    mock_kind text NOT NULL CHECK (mock_kind IN ('receipt','return')),
    mock_reference text NOT NULL, mock_carrier text NOT NULL,
    PRIMARY KEY (f1_filial, f1_doc, f1_serie),
    FOREIGN KEY (f1_filial, f1_fornece, f1_loja) REFERENCES fixture.sa2
);
CREATE TABLE IF NOT EXISTS fixture.sd1 (
    d1_filial text, d1_doc text, d1_serie text, d1_item integer, d1_cod text NOT NULL,
    d1_quant numeric(12,2) NOT NULL, d1_total numeric(14,2) NOT NULL,
    PRIMARY KEY (d1_filial, d1_doc, d1_serie, d1_item),
    FOREIGN KEY (d1_filial, d1_doc, d1_serie) REFERENCES fixture.sf1,
    FOREIGN KEY (d1_filial, d1_cod) REFERENCES fixture.sb1
);
CREATE TABLE IF NOT EXISTS fixture.se5 (
    e5_filial text, e5_tipodoc text CHECK (e5_tipodoc IN ('receivable','payable')), e5_numero text,
    e5_data date NOT NULL, e5_valor numeric(14,2) NOT NULL, e5_naturez text NOT NULL,
    PRIMARY KEY (e5_filial, e5_tipodoc, e5_numero),
    FOREIGN KEY (e5_filial, e5_naturez) REFERENCES fixture.sed
);
CREATE TABLE IF NOT EXISTS fixture.sd3 (
    d3_filial text, d3_doc text, d3_item integer, d3_cod text NOT NULL,
    d3_emissao date NOT NULL, d3_quant numeric(12,2) NOT NULL,
    d3_tm text NOT NULL CHECK (d3_tm IN ('sale','receipt','return')),
    PRIMARY KEY (d3_filial, d3_doc, d3_item, d3_tm),
    FOREIGN KEY (d3_filial, d3_cod) REFERENCES fixture.sb1
);
CREATE TABLE IF NOT EXISTS fixture.sf3 (
    f3_filial text, f3_nfiscal text, f3_serie text, f3_emissao date NOT NULL,
    f3_cfop text NOT NULL, f3_valcont numeric(14,2) NOT NULL, f3_icms numeric(14,2) NOT NULL,
    PRIMARY KEY (f3_filial, f3_nfiscal, f3_serie)
);
CREATE TABLE IF NOT EXISTS fixture.ct2 (
    ct2_filial text, ct2_lote text, ct2_data date NOT NULL, ct2_ccd text NOT NULL,
    ct2_debito text NOT NULL, ct2_credit text NOT NULL, ct2_valor numeric(14,2) NOT NULL,
    PRIMARY KEY (ct2_filial, ct2_lote),
    FOREIGN KEY (ct2_filial, ct2_ccd) REFERENCES fixture.ctt
);

CREATE OR REPLACE VIEW data_app.sales_items AS
SELECT n.f2_filial AS branch_id, n.f2_doc AS document, n.f2_serie AS series, d.d2_item AS item,
       n.f2_emissao AS issued_on, n.f2_cliente AS customer_code, a.a1_nome AS customer_name,
       d.d2_cod AS product_code, p.b1_desc AS product_name, g.bm_desc AS product_group,
       v.a3_cod AS seller_code, v.a3_nome AS seller_name, v.a3_regiao AS region,
       d.d2_quant AS quantity, (d.d2_total * 100)::bigint AS revenue_cents,
       round(d.d2_total * (52 + right(d.d2_cod, 1)::integer * 3))::bigint AS cost_cents,
       (d.d2_total * 100)::bigint - round(d.d2_total * (52 + right(d.d2_cod, 1)::integer * 3))::bigint AS margin_cents
FROM fixture.sf2 n
JOIN fixture.sd2 d ON (d.d2_filial,d.d2_doc,d.d2_serie,d.d2_cliente,d.d2_loja)
                    = (n.f2_filial,n.f2_doc,n.f2_serie,n.f2_cliente,n.f2_loja)
JOIN fixture.sa1 a ON (a.a1_filial,a.a1_cod,a.a1_loja) = (n.f2_filial,n.f2_cliente,n.f2_loja)
JOIN fixture.sb1 p ON (p.b1_filial,p.b1_cod) = (d.d2_filial,d.d2_cod)
LEFT JOIN fixture.sbm g ON g.bm_filial = d.d2_filial AND g.bm_grupo = 'G' || (1 + right(d.d2_cod,1)::integer % 4)
LEFT JOIN fixture.sa3 v ON v.a3_filial = n.f2_filial AND v.a3_cod = 'V' || (1 + right(n.f2_cliente,1)::integer % 5)
WHERE n.d_e_l_e_t_ = ' ' AND d.d_e_l_e_t_ = ' ' AND n.mock_status = 'issued';

CREATE OR REPLACE VIEW data_app.sales_orders AS
SELECT o.c5_filial AS branch_id, o.c5_num AS order_number, o.c5_emissao AS ordered_on,
       o.c5_cliente AS customer_code, d.c6_item AS item, d.c6_produto AS product_code,
       d.c6_qtdven AS quantity, (d.c6_valor * 100)::bigint AS total_cents,
       CASE WHEN n.f2_doc IS NULL THEN 'open' ELSE n.mock_status END AS status,
       n.f2_doc AS invoice_document, t.e4_descri AS payment_terms
FROM fixture.sc5 o JOIN fixture.sc6 d ON (d.c6_filial,d.c6_num) = (o.c5_filial,o.c5_num)
LEFT JOIN fixture.sf2 n ON (n.f2_filial,n.f2_doc,n.f2_cliente,n.f2_loja) = (o.c5_filial,o.c5_num,o.c5_cliente,o.c5_loja)
  AND n.f2_serie = '1' AND n.d_e_l_e_t_ = ' '
LEFT JOIN fixture.se4 t ON t.e4_filial = o.c5_filial AND t.e4_codigo = '28'
WHERE o.d_e_l_e_t_ = ' ' AND d.d_e_l_e_t_ = ' ';

CREATE OR REPLACE VIEW data_app.receivables AS
SELECT e.e1_filial AS branch_id, e.e1_num AS document, n.f2_cliente AS customer_code,
       n.f2_emissao AS issued_on, e.e1_vencto AS due_on, s.e5_data AS settled_on,
       (e.e1_saldo * 100)::bigint AS title_cents, (coalesce(s.e5_valor,0) * 100)::bigint AS settled_cents,
       ((e.e1_saldo - coalesce(s.e5_valor,0)) * 100)::bigint AS open_cents,
       CASE WHEN s.e5_data IS NULL THEN 'open' WHEN s.e5_data > e.e1_vencto THEN 'paid_late' ELSE 'paid_on_time' END AS status
FROM fixture.se1 e
JOIN fixture.sf2 n ON (n.f2_filial,n.f2_doc) = (e.e1_filial,e.e1_num)
  AND n.f2_serie = '1' AND n.d_e_l_e_t_ = ' ' AND n.mock_status = 'issued'
LEFT JOIN fixture.se5 s ON (s.e5_filial,s.e5_numero,s.e5_tipodoc) = (e.e1_filial,e.e1_num,'receivable')
WHERE e.d_e_l_e_t_ = ' ';

CREATE OR REPLACE VIEW data_app.payables AS
SELECT e.e2_filial AS branch_id, e.e2_num AS document, p.c7_fornece AS supplier_code,
       p.c7_emissao AS ordered_on, e.e2_vencto AS due_on, s.e5_data AS settled_on,
       (e.e2_saldo * 100)::bigint AS title_cents, (coalesce(s.e5_valor,0) * 100)::bigint AS settled_cents,
       ((e.e2_saldo - coalesce(s.e5_valor,0)) * 100)::bigint AS open_cents
FROM fixture.se2 e
JOIN fixture.sc7 p ON (p.c7_filial,p.c7_num) = (e.e2_filial,e.e2_num)
  AND p.c7_item = 1 AND p.d_e_l_e_t_ = ' '
LEFT JOIN fixture.se5 s ON (s.e5_filial,s.e5_numero,s.e5_tipodoc) = (e.e2_filial,e.e2_num,'payable')
WHERE e.d_e_l_e_t_ = ' ';

CREATE OR REPLACE VIEW data_app.cash_movements AS
SELECT m.e5_filial AS branch_id, m.e5_numero AS document, m.e5_tipodoc AS flow, m.e5_data AS settled_on,
       d.ed_descric AS nature, (m.e5_valor * 100)::bigint AS amount_cents,
       ((CASE WHEN m.e5_tipodoc = 'receivable' THEN m.e5_valor ELSE -m.e5_valor END) * 100)::bigint AS signed_cents
FROM fixture.se5 m JOIN fixture.sed d ON (d.ed_filial,d.ed_codigo) = (m.e5_filial,m.e5_naturez);

CREATE OR REPLACE VIEW data_app.purchase_receipts AS
SELECT n.f1_filial AS branch_id, n.f1_doc AS document, d.d1_item AS item, n.f1_emissao AS received_on,
       n.mock_reference AS order_number, n.f1_fornece AS supplier_code, s.a2_nome AS supplier_name,
       a.a4_nome AS carrier_name, d.d1_cod AS product_code, d.d1_quant AS quantity,
       (d.d1_total * 100)::bigint AS total_cents, n.f1_emissao - p.c7_emissao AS lead_days
FROM fixture.sf1 n JOIN fixture.sd1 d ON (d.d1_filial,d.d1_doc,d.d1_serie) = (n.f1_filial,n.f1_doc,n.f1_serie)
JOIN fixture.sa2 s ON (s.a2_filial,s.a2_cod,s.a2_loja) = (n.f1_filial,n.f1_fornece,n.f1_loja)
JOIN fixture.sc7 p ON (p.c7_filial,p.c7_num,p.c7_item) = (n.f1_filial,n.mock_reference,d.d1_item)
LEFT JOIN fixture.sa4 a ON (a.a4_filial,a.a4_cod) = (n.f1_filial,n.mock_carrier)
WHERE n.mock_kind = 'receipt';

CREATE OR REPLACE VIEW data_app.sales_returns AS
SELECT n.f1_filial AS branch_id, n.f1_doc AS document, d.d1_item AS item, n.f1_emissao AS returned_on,
       n.mock_reference AS original_document, o.f2_cliente AS customer_code, o.f2_emissao AS original_issued_on,
       d.d1_cod AS product_code, d.d1_quant AS quantity, (d.d1_total * 100)::bigint AS returned_cents
FROM fixture.sf1 n JOIN fixture.sd1 d ON (d.d1_filial,d.d1_doc,d.d1_serie) = (n.f1_filial,n.f1_doc,n.f1_serie)
JOIN fixture.sf2 o ON (o.f2_filial,o.f2_doc) = (n.f1_filial,n.mock_reference)
  AND o.f2_serie = '1' AND o.mock_status = 'issued' AND o.d_e_l_e_t_ = ' '
WHERE n.mock_kind = 'return';

CREATE OR REPLACE VIEW data_app.purchase_quotes AS
SELECT r.c1_filial AS branch_id, r.c1_num AS request_number, r.c1_item AS item, r.c1_emissao AS requested_on,
       q.c8_emissao AS quoted_on, r.c1_produto AS product_code, r.c1_quant AS quantity, q.c8_fornece AS supplier_code,
       (q.c8_total * 100)::bigint AS quoted_cents
FROM fixture.sc1 r LEFT JOIN fixture.sc8 q ON (q.c8_filial,q.c8_num,q.c8_item) = (r.c1_filial,r.c1_num,r.c1_item);

CREATE OR REPLACE VIEW data_app.stock_movements AS
SELECT d3_filial AS branch_id, d3_doc AS document, d3_item AS item, d3_cod AS product_code,
       d3_emissao AS moved_on, d3_tm AS movement, d3_quant AS signed_quantity FROM fixture.sd3;

CREATE OR REPLACE VIEW data_app.fiscal_documents AS
SELECT b.f3_filial AS branch_id, b.f3_nfiscal AS document, b.f3_serie AS series, b.f3_emissao AS issued_on,
       b.f3_cfop AS cfop, t.f4_texto AS operation, (b.f3_valcont * 100)::bigint AS fiscal_cents,
       (b.f3_icms * 100)::bigint AS mock_icms_cents
FROM fixture.sf3 b JOIN fixture.sf4 t ON (t.f4_filial,t.f4_cf) = (b.f3_filial,b.f3_cfop);

CREATE OR REPLACE VIEW data_app.ledger_entries AS
SELECT l.ct2_filial AS branch_id, l.ct2_lote AS batch, l.ct2_data AS posted_on, l.ct2_ccd AS cost_center,
       c.ctt_desc01 AS cost_center_name, l.ct2_debito AS debit_account, l.ct2_credit AS credit_account,
       (l.ct2_valor * 100)::bigint AS amount_cents
FROM fixture.ct2 l JOIN fixture.ctt c ON (c.ctt_filial,c.ctt_custo) = (l.ct2_filial,l.ct2_ccd);

CREATE OR REPLACE VIEW data_app.price_list AS
SELECT da1_filial AS branch_id, da1_codtab AS price_list, da1_codpro AS product_code,
       (da1_prcven * 100)::bigint AS unit_price_cents FROM fixture.da1;

CREATE OR REPLACE VIEW data_app.suppliers AS
SELECT a2_filial AS branch_id, a2_cod AS code, a2_loja AS store_code, a2_nome AS name
FROM fixture.sa2 WHERE d_e_l_e_t_ = ' ';

GRANT SELECT ON data_app.sales_items, data_app.sales_orders, data_app.receivables, data_app.payables,
    data_app.cash_movements, data_app.purchase_receipts, data_app.sales_returns, data_app.purchase_quotes,
    data_app.stock_movements, data_app.fiscal_documents, data_app.ledger_entries,
    data_app.price_list, data_app.suppliers TO erp_reader;
COMMIT;
