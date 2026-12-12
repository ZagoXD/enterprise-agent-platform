ALTER TABLE tasks DROP CONSTRAINT tasks_kind_check;
ALTER TABLE tasks ADD CONSTRAINT tasks_kind_check CHECK (
    kind IN ('invoice_dashboard', 'purchase_export', 'design_review', 'generated_app')
);
ALTER TABLE tasks DROP CONSTRAINT tasks_mode_check;
ALTER TABLE tasks ADD CONSTRAINT tasks_mode_check CHECK (
    (kind = 'generated_app' AND mode = 'local') OR
    (kind <> 'generated_app' AND mode IN ('mock', 'real'))
);
CREATE INDEX published_generated_apps ON tasks(area, updated_at DESC)
    WHERE kind='generated_app' AND status='DONE';
