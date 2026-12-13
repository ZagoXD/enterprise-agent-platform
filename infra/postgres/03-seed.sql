\connect espelho_bi

CREATE OR REPLACE FUNCTION fixture.seed_demo(reference_day date) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO fixture.branches VALUES ('01', 'Filial Norte'), ('02', 'Filial Centro'), ('03', 'Filial Sul')
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sa1 (a1_filial, a1_cod, a1_loja, a1_nome)
    SELECT id, 'C' || lpad(i::text, 4, '0'), '01', 'Cliente Fictício ' || id || '-' || lpad(i::text, 3, '0')
    FROM fixture.branches CROSS JOIN generate_series(1, 120) AS i ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sa2 (a2_filial, a2_cod, a2_loja, a2_nome)
    SELECT id, 'F' || lpad(i::text, 3, '0'), '01', 'Fornecedor Fictício ' || id || '-' || lpad(i::text, 2, '0')
    FROM fixture.branches CROSS JOIN generate_series(1, 25) AS i ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sb1 (b1_filial, b1_cod, b1_desc, b1_um)
    SELECT id, 'P' || lpad(i::text, 4, '0'), 'Produto Fictício ' || lpad(i::text, 3, '0'), 'UN'
    FROM fixture.branches CROSS JOIN generate_series(1, 120) AS i ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sf2 (f2_filial, f2_doc, f2_serie, f2_cliente, f2_loja, f2_emissao,
                             f2_valbrut, d_e_l_e_t_, mock_status, mock_issued_at)
    SELECT id, to_char(issued_on, 'YYYYMMDD') || lpad(n::text, 2, '0'), '1',
           'C' || lpad((1 + (extract(doy FROM issued_on)::integer + n) % 120)::text, 4, '0'),
           '01', issued_on, (10021 + n * 2159 + id::integer * 115 + extract(doy FROM issued_on)::integer) / 100.0,
           CASE WHEN n = 18 THEN '*' ELSE ' ' END,
           CASE WHEN n IN (16, 17) THEN 'cancelled' ELSE 'issued' END,
           (issued_on + time '00:05' + n * interval '20 minutes') AT TIME ZONE 'America/Sao_Paulo'
    FROM fixture.branches CROSS JOIN generate_series(1, 18) AS n
    CROSS JOIN LATERAL generate_series(0, 89) AS days_ago
    CROSS JOIN LATERAL (SELECT reference_day - days_ago AS issued_on) AS business_day
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sd2 (d2_filial, d2_doc, d2_serie, d2_cliente, d2_loja, d2_item, d2_cod, d2_quant, d2_total, d_e_l_e_t_)
    SELECT f2_filial, f2_doc, f2_serie, f2_cliente, f2_loja, n,
           'P' || lpad((1 + (extract(doy FROM f2_emissao)::integer + right(f2_cliente, 4)::integer + n * 17) % 120)::text, 4, '0'),
           n, CASE WHEN n = 1 THEN trunc(f2_valbrut / 2, 2) ELSE f2_valbrut - trunc(f2_valbrut / 2, 2) END,
           d_e_l_e_t_
    FROM fixture.sf2 CROSS JOIN generate_series(1, 2) AS n
    WHERE f2_emissao BETWEEN reference_day - 89 AND reference_day AND f2_serie = '1'
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sc5 (c5_filial, c5_num, c5_cliente, c5_loja, c5_emissao)
    SELECT f2_filial, f2_doc, f2_cliente, f2_loja, f2_emissao FROM fixture.sf2
    WHERE f2_emissao BETWEEN reference_day - 89 AND reference_day AND f2_serie = '1'
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sc6 (c6_filial, c6_num, c6_item, c6_produto, c6_qtdven, c6_valor)
    SELECT d2_filial, d2_doc, d2_item, d2_cod, d2_quant, d2_total FROM fixture.sd2
    WHERE d2_serie = '1' ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sc7 (c7_filial, c7_num, c7_item, c7_fornece, c7_loja, c7_produto,
                             c7_emissao, c7_quant, c7_total, d_e_l_e_t_)
    SELECT id, to_char(ordered_on, 'YYYYMMDD') || lpad(n::text, 2, '0'), 1,
           'F' || lpad((1 + n % 25)::text, 3, '0'), '01', 'P' || lpad((1 + n % 120)::text, 4, '0'),
           ordered_on, 5 + n * 3, (54031 + n * 1182) / 100.0,
           CASE WHEN n = 5 THEN '*' ELSE ' ' END
    FROM fixture.branches CROSS JOIN generate_series(1, 5) AS n
    CROSS JOIN LATERAL generate_series(0, 89) AS days_ago
    CROSS JOIN LATERAL (SELECT reference_day - days_ago AS ordered_on) AS business_day
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.se1 (e1_filial, e1_num, e1_vencto, e1_saldo)
    SELECT f2_filial, f2_doc, f2_emissao + 28, f2_valbrut FROM fixture.sf2
    WHERE f2_serie = '1' AND d_e_l_e_t_ = ' ' AND mock_status = 'issued'
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.se2 (e2_filial, e2_num, e2_vencto, e2_saldo)
    SELECT c7_filial, c7_num, c7_emissao + 35, c7_total FROM fixture.sc7 WHERE d_e_l_e_t_ = ' '
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sb2 (b2_filial, b2_cod, b2_local, b2_qatu)
    SELECT b1_filial, b1_cod, '0' || n::text, 10 + substring(b1_cod FROM 2)::integer * n
    FROM fixture.sb1 CROSS JOIN generate_series(1, 2) AS n ON CONFLICT DO NOTHING;
END;
$$;

CREATE OR REPLACE FUNCTION fixture.add_demo_invoice(branch text, reference_day date, invoice_ref text, amount_cents bigint)
RETURNS text LANGUAGE plpgsql AS $$
DECLARE
    doc text := 'DEMO-' || invoice_ref;
BEGIN
    IF invoice_ref IS NULL OR invoice_ref !~ '^[A-Za-z0-9_-]{1,32}$' OR amount_cents NOT BETWEEN 0 AND 100000000 THEN
        RAISE EXCEPTION 'invalid demo invoice';
    END IF;
    INSERT INTO fixture.sf2 (f2_filial, f2_doc, f2_serie, f2_cliente, f2_loja, f2_emissao,
                             f2_valbrut, mock_status, mock_issued_at)
    VALUES (branch, doc, 'DEMO', 'C0001', '01', reference_day, amount_cents / 100.0, 'issued',
            (reference_day + time '12:00') AT TIME ZONE 'America/Sao_Paulo')
    ON CONFLICT DO NOTHING;
    RETURN doc;
END;
$$;

REVOKE ALL ON FUNCTION fixture.seed_demo(date), fixture.add_demo_invoice(text, date, text, bigint) FROM PUBLIC;
SELECT fixture.seed_demo(coalesce(nullif(current_setting('demo.reference_day', true), '')::date,
                                 (now() AT TIME ZONE 'America/Sao_Paulo')::date));
