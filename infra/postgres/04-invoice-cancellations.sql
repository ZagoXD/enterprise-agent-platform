\connect erp_mock_db

BEGIN;
CREATE OR REPLACE VIEW api.invoice_cancellations AS
    SELECT f2_filial AS branch_id, f2_emissao AS issued_on, count(*) AS cancelled_count
    FROM fixture.sf2
    WHERE d_e_l_e_t_ = ' ' AND mock_status = 'cancelled'
    GROUP BY f2_filial, f2_emissao;
GRANT SELECT ON api.invoice_cancellations TO erp_reader;
COMMIT;
