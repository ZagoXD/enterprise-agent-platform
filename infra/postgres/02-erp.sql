\connect erp_mock_db

CREATE SCHEMA fixture;
CREATE SCHEMA api;
REVOKE ALL ON SCHEMA fixture FROM PUBLIC;
REVOKE ALL ON SCHEMA api FROM PUBLIC;

CREATE TABLE fixture.branches (
    id text PRIMARY KEY,
    name text NOT NULL
);
CREATE TABLE fixture.sa1 (
    a1_filial text REFERENCES fixture.branches,
    a1_cod text,
    a1_loja text,
    a1_nome text NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    r_e_c_n_o_ bigint GENERATED ALWAYS AS IDENTITY,
    PRIMARY KEY (a1_filial, a1_cod, a1_loja)
);
CREATE TABLE fixture.sa2 (
    a2_filial text REFERENCES fixture.branches,
    a2_cod text,
    a2_loja text,
    a2_nome text NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (a2_filial, a2_cod, a2_loja)
);
CREATE TABLE fixture.sb1 (
    b1_filial text REFERENCES fixture.branches,
    b1_cod text,
    b1_desc text NOT NULL,
    b1_um text NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (b1_filial, b1_cod)
);
CREATE TABLE fixture.sf2 (
    f2_filial text,
    f2_doc text,
    f2_serie text,
    f2_cliente text,
    f2_loja text,
    f2_emissao date NOT NULL,
    f2_valbrut numeric(14,2) NOT NULL CHECK (f2_valbrut >= 0),
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    r_e_c_n_o_ bigint GENERATED ALWAYS AS IDENTITY,
    mock_status text NOT NULL CHECK (mock_status IN ('issued', 'cancelled')),
    mock_issued_at timestamptz NOT NULL,
    PRIMARY KEY (f2_filial, f2_doc, f2_serie, f2_cliente, f2_loja),
    FOREIGN KEY (f2_filial, f2_cliente, f2_loja) REFERENCES fixture.sa1
);
CREATE INDEX sf2_branch_date_status ON fixture.sf2 (f2_filial, f2_emissao, mock_status);
CREATE TABLE fixture.sd2 (
    d2_filial text,
    d2_doc text,
    d2_serie text,
    d2_cliente text,
    d2_loja text,
    d2_item integer,
    d2_cod text NOT NULL,
    d2_quant numeric(12,2) NOT NULL,
    d2_total numeric(14,2) NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (d2_filial, d2_doc, d2_serie, d2_cliente, d2_loja, d2_item),
    FOREIGN KEY (d2_filial, d2_doc, d2_serie, d2_cliente, d2_loja) REFERENCES fixture.sf2,
    FOREIGN KEY (d2_filial, d2_cod) REFERENCES fixture.sb1
);
CREATE TABLE fixture.sc5 (
    c5_filial text,
    c5_num text,
    c5_cliente text NOT NULL,
    c5_loja text NOT NULL,
    c5_emissao date NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (c5_filial, c5_num),
    FOREIGN KEY (c5_filial, c5_cliente, c5_loja) REFERENCES fixture.sa1
);
CREATE TABLE fixture.sc6 (
    c6_filial text,
    c6_num text,
    c6_item integer,
    c6_produto text NOT NULL,
    c6_qtdven numeric(12,2) NOT NULL,
    c6_valor numeric(14,2) NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (c6_filial, c6_num, c6_item),
    FOREIGN KEY (c6_filial, c6_num) REFERENCES fixture.sc5,
    FOREIGN KEY (c6_filial, c6_produto) REFERENCES fixture.sb1
);
CREATE TABLE fixture.sc7 (
    c7_filial text,
    c7_num text,
    c7_item integer,
    c7_fornece text NOT NULL,
    c7_loja text NOT NULL,
    c7_produto text NOT NULL,
    c7_emissao date NOT NULL,
    c7_quant numeric(12,2) NOT NULL,
    c7_total numeric(14,2) NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (c7_filial, c7_num, c7_item),
    FOREIGN KEY (c7_filial, c7_fornece, c7_loja) REFERENCES fixture.sa2,
    FOREIGN KEY (c7_filial, c7_produto) REFERENCES fixture.sb1
);
CREATE INDEX sc7_branch_date ON fixture.sc7 (c7_filial, c7_emissao);
CREATE TABLE fixture.se1 (
    e1_filial text REFERENCES fixture.branches,
    e1_num text,
    e1_vencto date NOT NULL,
    e1_saldo numeric(14,2) NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (e1_filial, e1_num)
);
CREATE TABLE fixture.se2 (
    e2_filial text REFERENCES fixture.branches,
    e2_num text,
    e2_vencto date NOT NULL,
    e2_saldo numeric(14,2) NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (e2_filial, e2_num)
);
CREATE TABLE fixture.sb2 (
    b2_filial text,
    b2_cod text,
    b2_local text,
    b2_qatu numeric(12,2) NOT NULL,
    d_e_l_e_t_ char(1) NOT NULL DEFAULT ' ',
    PRIMARY KEY (b2_filial, b2_cod, b2_local),
    FOREIGN KEY (b2_filial, b2_cod) REFERENCES fixture.sb1
);

CREATE VIEW api.branches AS SELECT id, name FROM fixture.branches;
CREATE VIEW api.customers AS
    SELECT a1_filial AS branch_id, a1_cod AS code, a1_nome AS name FROM fixture.sa1
    WHERE d_e_l_e_t_ = ' ';
CREATE VIEW api.products AS
    SELECT b1_filial AS branch_id, b1_cod AS code, b1_desc AS name FROM fixture.sb1
    WHERE d_e_l_e_t_ = ' ';
CREATE VIEW api.invoices AS
    SELECT f2_filial AS branch_id, f2_doc AS document, f2_serie AS series,
           f2_emissao AS issued_on, f2_cliente AS customer_code, a1_nome AS customer_name,
           (f2_valbrut * 100)::bigint AS total_cents
    FROM fixture.sf2
    JOIN fixture.sa1 ON (a1_filial, a1_cod, a1_loja) = (f2_filial, f2_cliente, f2_loja)
    WHERE sf2.d_e_l_e_t_ = ' ' AND mock_status = 'issued';
CREATE VIEW api.purchase_orders AS
    SELECT c7_filial AS branch_id, c7_num AS order_number, c7_item AS item,
           c7_emissao AS ordered_on, c7_fornece AS supplier_code, a2_nome AS supplier_name,
           c7_produto AS product_code, c7_quant::text AS quantity, (c7_total * 100)::bigint AS total_cents
    FROM fixture.sc7
    JOIN fixture.sa2 ON (a2_filial, a2_cod, a2_loja) = (c7_filial, c7_fornece, c7_loja)
    WHERE sc7.d_e_l_e_t_ = ' ';
CREATE VIEW api.inventory AS
    SELECT b2_filial AS branch_id, b2_cod AS product_code, b1_desc AS product_name,
           sum(b2_qatu)::text AS quantity
    FROM fixture.sb2
    JOIN fixture.sb1 ON (b1_filial, b1_cod) = (b2_filial, b2_cod)
    WHERE sb2.d_e_l_e_t_ = ' ' AND sb1.d_e_l_e_t_ = ' '
    GROUP BY b2_filial, b2_cod, b1_desc;

GRANT USAGE ON SCHEMA api TO erp_reader;
GRANT SELECT ON api.branches, api.customers, api.products, api.invoices, api.purchase_orders, api.inventory TO erp_reader;
