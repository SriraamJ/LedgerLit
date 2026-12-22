CREATE TABLE quotations (
 company_id TEXT NOT NULL REFERENCES companies(id),
 id TEXT NOT NULL,
 number INTEGER NOT NULL,
 customer_id TEXT NOT NULL,
 revision INTEGER NOT NULL DEFAULT 1,
 status TEXT NOT NULL CHECK(status IN ('draft','sent','accepted','rejected','cancelled')),
 snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
 invoice_id TEXT,
 PRIMARY KEY(company_id,id),
 UNIQUE(company_id,number),
 UNIQUE(company_id,invoice_id),
 FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id),
 FOREIGN KEY(company_id,invoice_id) REFERENCES sales_invoices(company_id,id)
) STRICT;

CREATE TABLE quotation_history (
 company_id TEXT NOT NULL,
 quotation_id TEXT NOT NULL,
 revision INTEGER NOT NULL,
 recorded_at TEXT NOT NULL,
 snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
 PRIMARY KEY(company_id,quotation_id,revision),
 FOREIGN KEY(company_id,quotation_id) REFERENCES quotations(company_id,id)
) STRICT;
