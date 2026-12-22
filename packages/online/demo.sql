CREATE TABLE IF NOT EXISTS demo_workspace (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    quote_number integer NOT NULL DEFAULT 0,
    invoice_number integer NOT NULL DEFAULT 0
);
INSERT INTO demo_workspace (singleton) VALUES (true) ON CONFLICT DO NOTHING;

CREATE TABLE IF NOT EXISTS demo_customer (
    id text PRIMARY KEY,
    name text NOT NULL,
    state_code text NOT NULL
);
CREATE TABLE IF NOT EXISTS demo_item (
    id text PRIMARY KEY,
    name text NOT NULL,
    price_paise integer NOT NULL CHECK (price_paise >= 0),
    cost_paise integer NOT NULL CHECK (cost_paise >= 0),
    gst_bps integer NOT NULL CHECK (gst_bps > 0),
    stock_milli integer NOT NULL CHECK (stock_milli >= 0)
);

CREATE TABLE IF NOT EXISTS demo_document (
    id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('quotation','invoice')),
    reference text UNIQUE NOT NULL,
    customer_id text NOT NULL REFERENCES demo_customer,
    request jsonb NOT NULL,
    snapshot jsonb NOT NULL,
    quotation_id uuid UNIQUE REFERENCES demo_document,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (kind = 'invoice' OR quotation_id IS NULL)
);
CREATE TABLE IF NOT EXISTS demo_stock_issue (
    invoice_id uuid NOT NULL REFERENCES demo_document,
    item_id text NOT NULL REFERENCES demo_item,
    quantity_milli integer NOT NULL CHECK (quantity_milli > 0),
    cost_paise bigint NOT NULL CHECK (cost_paise >= 0),
    PRIMARY KEY (invoice_id, item_id)
);
CREATE TABLE IF NOT EXISTS demo_journal (
    invoice_id uuid NOT NULL REFERENCES demo_document,
    account text NOT NULL,
    debit_paise bigint NOT NULL CHECK (debit_paise >= 0),
    credit_paise bigint NOT NULL CHECK (credit_paise >= 0),
    PRIMARY KEY (invoice_id, account),
    CHECK (debit_paise = 0 OR credit_paise = 0)
);

INSERT INTO demo_customer (id, name, state_code) VALUES
    ('harbor', 'Demo Harbor Engineering', '33'),
    ('plateau', 'Demo Plateau Fabricators', '29')
ON CONFLICT DO NOTHING;
INSERT INTO demo_item (id, name, price_paise, cost_paise, gst_bps, stock_milli) VALUES
    ('bolt', 'Fastener set', 24000, 14500, 1800, 42000),
    ('spanner', 'Combination spanner', 59000, 45000, 1800, 18000),
    ('gauge', 'Pressure gauge', 895000, 730000, 1800, 9000)
ON CONFLICT DO NOTHING;
