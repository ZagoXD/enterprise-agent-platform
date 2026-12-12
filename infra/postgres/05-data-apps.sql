\connect erp_mock_db

BEGIN;
CREATE SCHEMA IF NOT EXISTS data_app;
REVOKE ALL ON SCHEMA data_app FROM PUBLIC;

CREATE OR REPLACE VIEW data_app.invoices AS
    SELECT f2_filial AS branch_id, f2_doc AS document, f2_serie AS series,
           f2_emissao AS issued_on, f2_cliente AS customer_code, a1_nome AS customer_name,
           (f2_valbrut * 100)::bigint AS total_cents, mock_status AS status
    FROM fixture.sf2
    JOIN fixture.sa1 ON (a1_filial, a1_cod, a1_loja) = (f2_filial, f2_cliente, f2_loja)
    WHERE sf2.d_e_l_e_t_ = ' ';

CREATE OR REPLACE VIEW data_app.customers AS
    SELECT branch_id, code, name FROM api.customers;

CREATE OR REPLACE VIEW data_app.products AS
    SELECT branch_id, code, name FROM api.products;

CREATE OR REPLACE VIEW data_app.purchase_orders AS
    SELECT branch_id, order_number, item, ordered_on, supplier_code, supplier_name,
           product_code, quantity::numeric AS quantity, total_cents
    FROM api.purchase_orders;

CREATE OR REPLACE VIEW data_app.inventory AS
    SELECT branch_id, product_code, product_name, quantity::numeric AS quantity
    FROM api.inventory;

GRANT USAGE ON SCHEMA data_app TO erp_reader;
GRANT SELECT ON data_app.invoices, data_app.customers, data_app.products,
                data_app.purchase_orders, data_app.inventory TO erp_reader;
COMMIT;
