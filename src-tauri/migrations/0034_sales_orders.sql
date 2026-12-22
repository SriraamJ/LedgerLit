CREATE TABLE sales_orders (
 company_id TEXT NOT NULL REFERENCES companies(id),
 id TEXT NOT NULL,
 number INTEGER NOT NULL,
 quotation_id TEXT NOT NULL,
 quote_snapshot TEXT NOT NULL CHECK(json_valid(quote_snapshot)),
 location_id TEXT,
 confirmed_on TEXT NOT NULL,
 expires_on TEXT NOT NULL CHECK(expires_on>=confirmed_on),
 status TEXT NOT NULL CHECK(status IN ('confirmed','cancelled','expired','fulfilled')),
 invoice_id TEXT,
 PRIMARY KEY(company_id,id),
 UNIQUE(company_id,number),
 UNIQUE(company_id,invoice_id),
 FOREIGN KEY(company_id,quotation_id) REFERENCES quotations(company_id,id),
 FOREIGN KEY(location_id) REFERENCES stock_locations(id),
 FOREIGN KEY(company_id,invoice_id) REFERENCES sales_invoices(company_id,id)
) STRICT;

CREATE UNIQUE INDEX sales_order_open_quote ON sales_orders(company_id,quotation_id) WHERE status='confirmed';
CREATE INDEX sales_order_warehouse ON sales_orders(company_id,location_id,expires_on) WHERE status='confirmed';

CREATE TABLE sales_order_reservations (
 company_id TEXT NOT NULL,
 order_id TEXT NOT NULL,
 product_id TEXT NOT NULL,
 quantity_milli INTEGER NOT NULL CHECK(quantity_milli>0),
 PRIMARY KEY(company_id,order_id,product_id),
 FOREIGN KEY(company_id,order_id) REFERENCES sales_orders(company_id,id),
 FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id)
) STRICT;

CREATE INDEX sales_order_reserved_product ON sales_order_reservations(company_id,product_id,order_id);
