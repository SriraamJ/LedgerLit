CREATE TABLE customer_billing_policies (
    company_id TEXT NOT NULL,
    customer_id TEXT NOT NULL,
    credit_limit_paise INTEGER CHECK(credit_limit_paise>=0),
    enforce_limit INTEGER NOT NULL CHECK(enforce_limit IN (0,1)),
    payment_term TEXT NOT NULL CHECK(payment_term IN ('manual','advance','immediate','net')),
    term_days INTEGER CHECK(term_days BETWEEN 1 AND 365),
    pricing_json TEXT NOT NULL CHECK(json_valid(pricing_json)),
    revision INTEGER NOT NULL CHECK(revision>0),
    PRIMARY KEY(company_id,customer_id),
    FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id),
    CHECK((payment_term='net')=(term_days IS NOT NULL)),
    CHECK(enforce_limit=0 OR credit_limit_paise IS NOT NULL)
) STRICT;

CREATE TABLE business_labels (
    company_id TEXT NOT NULL REFERENCES companies(id),
    id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('branch','employee','category')),
    name TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY(company_id,id),
    UNIQUE(company_id,kind,name)
) STRICT;

CREATE TABLE product_categories (
    company_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    category_id TEXT NOT NULL,
    PRIMARY KEY(company_id,product_id),
    FOREIGN KEY(company_id,product_id) REFERENCES products(company_id,id),
    FOREIGN KEY(company_id,category_id) REFERENCES business_labels(company_id,id)
) STRICT;

CREATE TABLE customer_follow_ups (
    company_id TEXT NOT NULL,
    id TEXT NOT NULL,
    customer_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('sales','quotation','payment')),
    reference TEXT NOT NULL,
    due_on TEXT NOT NULL,
    employee_id TEXT,
    status TEXT NOT NULL CHECK(status IN ('open','completed')),
    revision INTEGER NOT NULL CHECK(revision>0),
    PRIMARY KEY(company_id,id),
    FOREIGN KEY(company_id,customer_id) REFERENCES customers(company_id,id),
    FOREIGN KEY(company_id,employee_id) REFERENCES business_labels(company_id,id)
) STRICT;

CREATE INDEX customer_follow_ups_due ON customer_follow_ups(company_id,status,due_on);

CREATE TABLE customer_follow_up_history (
    company_id TEXT NOT NULL,
    follow_up_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    date TEXT NOT NULL,
    author TEXT NOT NULL,
    remark TEXT NOT NULL,
    due_on TEXT NOT NULL,
    employee_name TEXT,
    status TEXT NOT NULL,
    PRIMARY KEY(company_id,follow_up_id,revision),
    FOREIGN KEY(company_id,follow_up_id) REFERENCES customer_follow_ups(company_id,id)
) STRICT;
