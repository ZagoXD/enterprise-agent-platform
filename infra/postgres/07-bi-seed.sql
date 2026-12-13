\connect espelho_bi

CREATE OR REPLACE FUNCTION fixture.seed_bi(reference_day date) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    -- Quatro trimestres completos para comparações e um trimestre de margem na borda.
    PERFORM fixture.seed_demo(reference_day - 90 * offset_window)
    FROM generate_series(0, 4) AS waves(offset_window);

    INSERT INTO fixture.sa3
    SELECT id, 'V' || n, 'Vendedor Demo ' || id || '-' || n, (ARRAY['Nordeste','Sudeste','Sul','Centro-Oeste','Norte'])[n]
    FROM fixture.branches CROSS JOIN generate_series(1,5) n ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sa4
    SELECT id, 'T' || n, 'Transportadora Demo ' || n
    FROM fixture.branches CROSS JOIN generate_series(1,3) n ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sbm
    SELECT id, 'G' || n, (ARRAY['Ferramentas','Consumíveis','Equipamentos','Reposição'])[n]
    FROM fixture.branches CROSS JOIN generate_series(1,4) n ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sf4
    SELECT id, code, cfop, label FROM fixture.branches
    CROSS JOIN (VALUES ('501','5102','Venda interna sintética'),('601','6102','Venda interestadual sintética')) t(code,cfop,label)
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.se4
    SELECT id, code, label, days FROM fixture.branches
    CROSS JOIN (VALUES ('28','28 dias',28),('35','35 dias',35)) t(code,label,days)
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sed
    SELECT id, code, label FROM fixture.branches
    CROSS JOIN (VALUES ('VEN','Recebimento de venda'),('COM','Pagamento de compra')) t(code,label)
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.ctt
    SELECT id, code, label FROM fixture.branches
    CROSS JOIN (VALUES ('CV','Comercial'),('CP','Compras')) t(code,label) ON CONFLICT DO NOTHING;
    INSERT INTO fixture.da1
    SELECT b1_filial, 'BASE', b1_cod, 18 + substring(b1_cod FROM 2)::numeric * 1.15
    FROM fixture.sb1 ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sc1
    SELECT c7_filial,c7_num,c7_item,c7_produto,c7_emissao - 5,c7_quant
    FROM fixture.sc7 WHERE d_e_l_e_t_ = ' ' AND c7_emissao BETWEEN reference_day - 449 AND reference_day
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sc8
    SELECT r.c1_filial,r.c1_num,r.c1_item,s.a2_cod,s.a2_loja,p.c7_emissao - 2,round(p.c7_total * (1 + n * 0.06),2)
    FROM fixture.sc1 r JOIN fixture.sc7 p ON (r.c1_filial,r.c1_num,r.c1_item) = (p.c7_filial,p.c7_num,p.c7_item)
    CROSS JOIN generate_series(0,1) n
    JOIN fixture.sa2 s ON s.a2_filial = r.c1_filial AND s.a2_loja = '01'
      AND s.a2_cod = CASE WHEN n = 0 THEN p.c7_fornece ELSE 'F025' END
    WHERE r.c1_emissao BETWEEN reference_day - 454 AND reference_day
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sf1 (f1_filial,f1_doc,f1_serie,f1_fornece,f1_loja,f1_emissao,f1_valbrut,mock_kind,mock_reference,mock_carrier)
    SELECT c7_filial, 'ENT-' || c7_num, '1', c7_fornece, c7_loja, c7_emissao + lag_days, c7_total,
           'receipt', c7_num, 'T' || (1 + right(c7_num,1)::integer % 3)
    FROM fixture.sc7
    CROSS JOIN LATERAL (SELECT 3 + right(c7_num,1)::integer + c7_filial::integer AS lag_days) timing
    WHERE c7_item = 1 AND d_e_l_e_t_ = ' ' AND c7_emissao >= reference_day - 449
      AND c7_emissao + lag_days <= reference_day
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sf1 (f1_filial,f1_doc,f1_serie,f1_emissao,f1_valbrut,mock_kind,mock_reference,mock_carrier)
    SELECT f2_filial, 'DEV-' || f2_doc, '1', f2_emissao + 5, round(f2_valbrut * 0.20,2),
           'return', f2_doc, 'T1'
    FROM fixture.sf2
    WHERE f2_serie = '1' AND d_e_l_e_t_ = ' ' AND mock_status = 'issued' AND f2_doc LIKE '%12'
      AND f2_emissao BETWEEN reference_day - 449 AND reference_day - 5
      AND extract(isodow FROM f2_emissao) = CASE WHEN f2_filial = '02' THEN 2 ELSE 5 END
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sd1
    SELECT n.f1_filial,n.f1_doc,n.f1_serie,p.c7_item,p.c7_produto,p.c7_quant,p.c7_total
    FROM fixture.sf1 n JOIN fixture.sc7 p ON (p.c7_filial,p.c7_num) = (n.f1_filial,n.mock_reference)
    WHERE n.mock_kind = 'receipt' AND p.c7_item = 1 AND p.d_e_l_e_t_ = ' '
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sd1
    SELECT n.f1_filial,n.f1_doc,n.f1_serie,1,d.d2_cod,1,n.f1_valbrut
    FROM fixture.sf1 n JOIN fixture.sd2 d ON (d.d2_filial,d.d2_doc) = (n.f1_filial,n.mock_reference)
    WHERE n.mock_kind = 'return' AND d.d2_serie = '1' AND d.d2_item = 1 AND d.d_e_l_e_t_ = ' '
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.se5
    SELECT e1_filial, 'receivable', e1_num, e1_vencto + lag_days, e1_saldo, 'VEN'
    FROM fixture.se1
    CROSS JOIN LATERAL (SELECT CASE WHEN e1_filial = '02' AND e1_num LIKE '%04' THEN 14
                                    WHEN e1_num LIKE '%09' THEN 21 ELSE -2 END AS lag_days) timing
    WHERE e1_vencto BETWEEN reference_day - 449 AND reference_day + 2
      AND e1_vencto + lag_days <= reference_day AND e1_num NOT LIKE '%15' AND d_e_l_e_t_ = ' '
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.se5
    SELECT e2_filial, 'payable', e2_num, e2_vencto, e2_saldo, 'COM'
    FROM fixture.se2 WHERE e2_vencto BETWEEN reference_day - 449 AND reference_day AND d_e_l_e_t_ = ' '
    ON CONFLICT DO NOTHING;

    INSERT INTO fixture.sd3
    SELECT branch_id, document, item, product_code, issued_on, -quantity, 'sale'
    FROM data_app.sales_items WHERE series = '1' AND issued_on BETWEEN reference_day - 449 AND reference_day
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sd3
    SELECT n.f1_filial,n.f1_doc,d.d1_item,d.d1_cod,n.f1_emissao,d.d1_quant,n.mock_kind
    FROM fixture.sf1 n JOIN fixture.sd1 d ON (d.d1_filial,d.d1_doc,d.d1_serie) = (n.f1_filial,n.f1_doc,n.f1_serie)
    ON CONFLICT DO NOTHING;
    INSERT INTO fixture.sf3
    SELECT f2_filial,f2_doc,f2_serie,f2_emissao,CASE WHEN f2_filial = '03' THEN '6102' ELSE '5102' END,
           f2_valbrut,round(f2_valbrut * 0.12,2)
    FROM fixture.sf2 WHERE f2_serie = '1' AND mock_status = 'issued' AND d_e_l_e_t_ = ' '
      AND f2_emissao BETWEEN reference_day - 449 AND reference_day ON CONFLICT DO NOTHING;
    INSERT INTO fixture.ct2
    SELECT e5_filial, e5_tipodoc || '-' || e5_numero, e5_data,
           CASE WHEN e5_tipodoc = 'receivable' THEN 'CV' ELSE 'CP' END,
           CASE WHEN e5_tipodoc = 'receivable' THEN 'CAIXA' ELSE 'FORNECEDORES' END,
           CASE WHEN e5_tipodoc = 'receivable' THEN 'CLIENTES' ELSE 'CAIXA' END, e5_valor
    FROM fixture.se5 ON CONFLICT DO NOTHING;

    IF pg_database_size(current_database()) > 1000000000 THEN
        RAISE EXCEPTION 'Limite de 1 GB excedido no espelho de demonstração';
    END IF;
END;
$$;
REVOKE ALL ON FUNCTION fixture.seed_bi(date) FROM PUBLIC;
SELECT fixture.seed_bi(coalesce(nullif(current_setting('demo.reference_day', true), '')::date,
                               (now() AT TIME ZONE 'America/Sao_Paulo')::date));
