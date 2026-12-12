ALTER TABLE tasks DROP CONSTRAINT tasks_kind_check;
ALTER TABLE tasks ADD CONSTRAINT tasks_kind_check
    CHECK (kind IN ('invoice_dashboard', 'purchase_export', 'design_review'));
ALTER TABLE tasks ADD CONSTRAINT design_review_status_check
    CHECK (kind <> 'design_review' OR status IN ('DRAFT', 'BACKLOG', 'CANCELLED'));
