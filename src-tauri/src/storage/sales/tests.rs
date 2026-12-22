use super::credit_notes::{CreditAdjustment, CreditLineInput, CreditNoteInput, CreditTaxTreatment};
use super::filing::{FilingFrequency, PreflightInput};
use super::payments::{AllocationInput, PaymentDirection, PaymentInput, PaymentMode};
use super::purchases::{ItcStatus, PurchaseInput, PurchaseLineInput, SupplierInput};
use super::*;
use crate::storage::reports::MoneyAccount;
use std::sync::{Arc, Barrier};

fn fixture(store: &mut Store) -> (Account, SaleInput) {
    dated_fixture(store, "2017-04-01", "2017-07-01")
}

fn dated_fixture(store: &mut Store, financial_year: &str, start: &str) -> (Account, SaleInput) {
    dated_fixture_with_product(store, financial_year, start, |store, date| {
        store
            .create_product(ProductInput {
                name: "Example item".into(),
                barcode: None,
                sale_price_paise: 4_000,
                gst_bps: 1_800,
                opening_date: date,
                opening_milli: 4_000,
                opening_unit_cost_paise: 1_200,
            })
            .unwrap()
    })
}

fn dated_fixture_with_product(
    store: &mut Store,
    financial_year: &str,
    start: &str,
    create_product: impl FnOnce(&mut Store, NaiveDate) -> Uuid,
) -> (Account, SaleInput) {
    let owner = store
        .create_company(
            serde_json::from_value(json!({
                "legalName": "Example Trading", "stateCode": "27", "address": "Example address",
                "gstin": "27AAPFU0939F1ZV", "taxpayerType": "regular", "effectiveOn": start,
                "financialYearStartsOn": financial_year, "ownerName": "Owner",
                "ownerPassword": "example-password"
            }))
            .unwrap(),
        )
        .unwrap();
    let date = start.parse::<NaiveDate>().unwrap();
    let customer_id = store
        .create_customer(CustomerInput {
            name: "Customer".into(),
            state_code: "27".into(),
            gstin: None,
            billing_address: "Address".into(),
        })
        .unwrap();
    let product_id = create_product(store, date);
    let series_id = store.create_invoice_series(date, "SALE").unwrap();
    let sale = SaleInput {
        request_id: Uuid::new_v4(),
        customer_id,
        new_customer: None,
        customer_phone: None,
        series_id,
        invoice_date: date,
        due_date: None,
        place_of_supply: "27".into(),
        local_tax: LocalTax::Sgst,
        location_id: None,
        expiry_picks: None,
        customer_pricing: None,
        billing_policy_revision: None,
        credit_override_reason: None,
        branch_id: None,
        salesperson_id: None,
        lines: vec![SaleLineInput {
            product_id,
            quantity_milli: 2_500,
            discount_paise: 0,
            treatment: SupplyTreatment::Taxable,
        }],
    };
    (owner, sale)
}

fn copy(input: &SaleInput) -> SaleInput {
    serde_json::from_value(json!(input)).unwrap()
}

#[test]
fn customer_terms_pricing_credit_and_reports_use_posted_documents() {
    use super::business_labels::LabelKind;

    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let customer = sale.customer_id;
    let date = sale.invoice_date;
    let through = date.checked_add_days(chrono::Days::new(32)).unwrap();
    for (kind, name) in [(LabelKind::Branch, "Retail"), (LabelKind::Employee, "Anita"), (LabelKind::Category, "Parts")] {
        store.add_business_label(kind, name).unwrap();
    }
    let labels = json!(store.business_labels().unwrap());
    let id = |kind| labels.as_array().unwrap().iter().find(|row| row["kind"] == kind).unwrap()["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    sale.branch_id = Some(id("branch"));
    sale.salesperson_id = Some(id("employee"));
    store.assign_product_category(product, Some(id("category"))).unwrap();
    store.save_customer_billing(customer, serde_json::from_value(json!({
        "revision":0,"creditLimitPaise":9000,"enforceLimit":true,"paymentTerm":"net","termDays":30,"pricing":[
            {"productId":null,"minimumMilli":0,"unitPricePaise":null,"discountBps":500},
            {"productId":product,"minimumMilli":2000,"unitPricePaise":3500,"discountBps":null}
        ]
    })).unwrap()).unwrap();
    sale.lines[0].quantity_milli = 1500;
    sale.lines.push(SaleLineInput { product_id: product, quantity_milli: 1000, discount_paise: 0, treatment: SupplyTreatment::Taxable });
    let original_stock = balance(&store);
    assert!(matches!(store.post_sale(copy(&sale)), Err(Error::Invalid(message)) if message.contains("credit limit")));
    assert_eq!(balance(&store), original_stock);
    assert!(store.customer_purchase_history(customer, date, through).unwrap().is_empty());
    sale.credit_override_reason = Some("Approved for an established customer".into());
    let posted = store.post_sale(copy(&sale)).unwrap();
    assert_eq!(posted.net_paise, 8750);
    assert_eq!(posted.total_paise, 10326);
    let invoice = store.sales_invoice(posted.id).unwrap();
    assert_eq!(invoice["dueDate"], "2017-07-31");
    assert_eq!(invoice["branchName"], "Retail");
    assert_eq!(invoice["salespersonName"], "Anita");
    let credit_audits: i64 = store.db.query_row(
        "SELECT count(*) FROM audit_events WHERE entity_id=?1 AND reason=?2",
        params![posted.id.to_string(), "Approved for an established customer"], |row| row.get(0),
    ).unwrap();
    assert_eq!(credit_audits, 1);
    let history = json!(store.customer_purchase_history(customer, date, through).unwrap());
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["unitPricePaise"], 3500);
    assert_eq!(json!(store.customer_billing(customer).unwrap())["usedCreditPaise"], 10326);

    let supplier_id = supplier(&mut store, true);
    let mut purchase = bill(supplier_id, product);
    purchase.branch_id = sale.branch_id;
    store.post_purchase(purchase).unwrap();
    let period = json!({"from":date,"through":through});
    let comparison = json!({"from":"2017-07-01","through":"2017-07-01"});
    let build_report = |group| json!(store.business_analytics(serde_json::from_value(json!({
        "period":period,"comparison":comparison,"grain":"monthly","groupBy":group
    })).unwrap()).unwrap());
    let report = build_report("branch");
    assert_eq!(report["groups"][0]["name"], "Retail");
    assert_eq!(report["groups"][0]["current"]["salesPaise"], 8750);
    assert_eq!(report["groups"][0]["current"]["purchasesPaise"], 2000);
    assert_eq!(report["current"]["creditSalesPaise"], 8750);
    assert_eq!(report["current"]["grossProfitPaise"], 5750);
    assert_eq!(report["customers"][0]["overduePaise"], 10326);
    assert_eq!(report["aging"][1], 10326);
    assert_eq!(build_report("category")["groups"][0]["name"], "Parts");

    let follow_up = Uuid::new_v4();
    let change = |revision, completed, remark| serde_json::from_value(json!({
        "id":follow_up,"customerId":customer,"revision":revision,"kind":"payment","reference":posted.invoice_number,
        "dueOn":date,"employeeId":id("employee"),"completed":completed,"remark":remark
    })).unwrap();
    store.save_customer_follow_up(change(None, false, "Send statement")).unwrap();
    let due = json!(store.customer_follow_ups(Some(customer), true).unwrap());
    assert_eq!(due[0]["employeeName"], "Anita");
    store.save_customer_follow_up(change(Some(1), true, "Customer confirmed receipt")).unwrap();
    assert!(store.customer_follow_ups(Some(customer), true).unwrap().is_empty());
    let updates = json!(store.customer_follow_up_history(follow_up).unwrap());
    assert_eq!(updates[0]["remark"], "Customer confirmed receipt");
    assert_eq!(updates[1]["remark"], "Send statement");
}

fn cancellation_input(invoice_id: Uuid, date: NaiveDate) -> cancellation::CancelInvoiceInput {
    serde_json::from_value(json!({"invoiceId":invoice_id,"date":date,"reason":"Order withdrawn"}))
        .unwrap()
}

#[test]
fn invoice_cancellation_reverses_fifo_and_journal_and_remains_in_table_13() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let month = sale.invoice_date;
    let date = month.checked_add_days(chrono::Days::new(2)).unwrap();
    let product = sale.lines[0].product_id;
    let customer = sale.customer_id;
    let depot = store.add_stock_location("Depot").unwrap();
    store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":null,"toLocationId":depot,
        "date":month,"quantityMilli":2000,"reason":"Supply depot"
    })).unwrap()).unwrap();
    store
        .set_product_filing_codes(product, "01012100", "NOS")
        .unwrap();
    sale.location_id = Some(depot);
    sale.lines[0].quantity_milli = 1000;
    let invoice = store.post_sale(copy(&sale)).unwrap();
    sale.request_id = Uuid::new_v4();
    sale.location_id = None;
    let other = store.post_sale(copy(&sale)).unwrap();
    let review = json!(store
        .cancel_sales_invoice(cancellation_input(invoice.id, date), true)
        .unwrap());
    assert_eq!(review["restoredValuePaise"], 1200);
    assert_eq!(review["reversedTotalPaise"], 4720);
    assert_eq!(balance(&store), (2000, 2400));
    assert!(store.sales_invoice(invoice.id).unwrap()["cancellation"].is_null());

    store
        .db
        .execute_batch(
            "CREATE TRIGGER reject_cancel BEFORE INSERT ON audit_events WHEN NEW.action='cancel'
         BEGIN SELECT RAISE(ABORT,'test rollback'); END;",
        )
        .unwrap();
    assert!(store
        .cancel_sales_invoice(cancellation_input(invoice.id, date), false)
        .is_err());
    assert_eq!(balance(&store), (2000, 2400));
    store
        .db
        .execute_batch("DROP TRIGGER reject_cancel")
        .unwrap();
    let first = json!(store
        .cancel_sales_invoice(cancellation_input(invoice.id, date), false)
        .unwrap());
    assert_eq!(
        first,
        json!(store
            .cancel_sales_invoice(cancellation_input(invoice.id, date), false)
            .unwrap())
    );
    assert_eq!(balance(&store), (3000, 3600));
    assert_eq!(
        store.sales_invoice(invoice.id).unwrap()["cancellation"]["reason"],
        "Order withdrawn"
    );
    assert_eq!(store.sales_invoice(invoice.id).unwrap()["totalPaise"], 4720);
    assert_eq!(
        store
            .audit_events(30, 0)
            .unwrap()
            .iter()
            .filter(|event| event.action == "cancel")
            .count(),
        1
    );
    let ledger = json!(store.stock_ledger(product, 0).unwrap());
    assert_eq!(ledger[0]["kind"], "sales_invoice_cancellation");
    assert_eq!(ledger[0]["locationName"], "Depot");
    assert_eq!(ledger[0]["valuePaise"], 1200);
    let before = store
        .outstanding_documents(
            PaymentDirection::CustomerReceipt,
            month,
            Some(customer),
            20,
            0,
        )
        .unwrap();
    let after = store
        .outstanding_documents(
            PaymentDirection::CustomerReceipt,
            date,
            Some(customer),
            20,
            0,
        )
        .unwrap();
    assert_eq!(before.len(), 2);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].document_id, other.id.to_string());
    let mut invalid_receipt = payment(
        PaymentDirection::CustomerReceipt,
        customer,
        invoice.id,
        2,
        PaymentMode::Cash,
        100,
    );
    invalid_receipt.payment_date = date;
    assert!(store.post_payment(invalid_receipt).is_err());
    let workspace = json!(store.workspace_period(month, date).unwrap());
    assert_eq!(workspace["salesPaise"], 4000);
    assert_eq!(workspace["receivablePaise"], 4720);
    let row = workspace["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(invoice.id))
        .unwrap();
    assert_eq!(row["cancellationDate"], date.to_string());

    let reconciliation = preflight(&store, month, Some(0));
    assert_eq!(reconciliation["cancelledInvoices"], 1);
    assert_eq!(reconciliation["books"]["netPaise"], 4000);
    assert_eq!(reconciliation["difference"]["netPaise"], 0);
    let preview: Value =
        serde_json::from_str(reconciliation["previewJson"].as_str().unwrap()).unwrap();
    let range = &preview["doc_issue"]["doc_det"][0]["docs"][0];
    assert_eq!(range["totnum"], 2);
    assert_eq!(range["cancel"], 1);
    assert_eq!(range["net_issue"], 1);
    let series = store.create_credit_note_series(date, "CN").unwrap();
    assert!(store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            date,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 1000
            },
            gst_credit()
        ))
        .is_err());

    sale.request_id = Uuid::new_v4();
    let next = store.post_sale(sale).unwrap();
    assert_eq!(next.invoice_number, "SALE/000003");
}

#[test]
fn direct_cancellation_rejects_receipts_locked_periods_and_backdated_stock_changes() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let month = sale.invoice_date;
    let customer = sale.customer_id;
    sale.lines[0].quantity_milli = 1000;
    let paid = store.post_sale(copy(&sale)).unwrap();
    store
        .post_payment(payment(
            PaymentDirection::CustomerReceipt,
            customer,
            paid.id,
            2,
            PaymentMode::Cash,
            100,
        ))
        .unwrap();
    let error = store
        .cancel_sales_invoice(cancellation_input(paid.id, month), true)
        .unwrap_err();
    assert!(error.to_string().contains("receipt"));

    sale.request_id = Uuid::new_v4();
    let other = store.post_sale(copy(&sale)).unwrap();
    sale.request_id = Uuid::new_v4();
    sale.invoice_date = month.succ_opt().unwrap();
    store.post_sale(sale).unwrap();
    assert!(store
        .cancel_sales_invoice(cancellation_input(other.id, month), true)
        .unwrap_err()
        .to_string()
        .contains("predates"));
    let filing = store.create_filing_period(month).unwrap();
    store
        .db
        .execute(
            "UPDATE filing_periods SET gstr1_exported_at=?1 WHERE id=?2",
            params![now(), filing.id],
        )
        .unwrap();
    store.mark_period_filed(month).unwrap();
    let error = store
        .cancel_sales_invoice(
            cancellation_input(other.id, month.succ_opt().unwrap()),
            false,
        )
        .unwrap_err();
    assert!(error.to_string().contains("credit note"));
    assert!(store.sales_invoice(other.id).unwrap()["cancellation"].is_null());
}

#[test]
fn einvoice_drafts_use_posted_amounts_and_audited_filing_codes() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let domestic_consumer = store
        .post_sale({
            let mut consumer = copy(&sale);
            consumer.lines[0].quantity_milli = 10;
            consumer
        })
        .unwrap();
    sale.request_id = Uuid::new_v4();
    sale.customer_id = store
        .create_customer(CustomerInput {
            name: "Example buyer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "19 Buyer Street".into(),
        })
        .unwrap();
    sale.lines[0].quantity_milli = 1_333;
    sale.lines[0].discount_paise = 31;
    let domestic = store.post_sale(copy(&sale)).unwrap();
    let request = |invoice_id: Uuid, pin: &str| {
        serde_json::from_value::<einvoice::EInvoiceInput>(json!({
        "invoiceId": invoice_id, "buyerLegalName": "Example buyer LLP",
        "seller": {"address1": "92 Seller Street", "address2": "", "city": "Pune", "pin": pin},
        "buyer": {"address1": "19 Buyer Street", "address2": "Floor 2", "city": "Mumbai", "pin": "400001"}
    })).unwrap()
    };
    assert!(store
        .einvoice_review(request(domestic_consumer.id, "411001"))
        .is_err());
    let blocked = json!(store.einvoice_review(request(domestic.id, "123")).unwrap());
    assert!(blocked["json"].is_null());
    assert!(blocked["issues"][0].as_str().unwrap().contains("PIN"));
    assert!(blocked["issues"][1].as_str().unwrap().contains("HSN"));

    store
        .record_invoice_line_filing_codes(
            domestic.id,
            1,
            "01012100",
            "NOS",
            "Confirmed classification",
        )
        .unwrap();
    let prepared = json!(store
        .einvoice_review(request(domestic.id, "411001"))
        .unwrap());
    let body: Value = serde_json::from_str(prepared["json"].as_str().unwrap()).unwrap();
    let doc = &body[0];
    assert_eq!(doc["Version"], "1.1");
    assert_eq!(doc["DocDtls"]["Dt"], "01/09/2026");
    assert_eq!(doc["BuyerDtls"]["LglNm"], "Example buyer LLP");
    assert_eq!(doc["SellerDtls"]["Pin"], 411001);
    assert!(doc["SellerDtls"].get("Addr2").is_none());
    assert!(doc.get("Irn").is_none());
    assert_eq!(doc["ItemList"][0]["Qty"].to_string(), "1.333");
    assert_eq!(doc["ItemList"][0]["HsnCd"], "01012100");
    assert_eq!(doc["ItemList"][0]["TotAmt"].to_string(), "53.32");
    assert_eq!(doc["ItemList"][0]["Discount"].to_string(), "0.31");
    assert_eq!(doc["ItemList"][0]["CgstAmt"].to_string(), "4.77");
    assert_eq!(doc["ItemList"][0]["SgstAmt"].to_string(), "4.77");
    assert_eq!(doc["ValDtls"]["TotInvVal"].to_string(), "62.55");
    assert!(store.sales_invoice(domestic.id).unwrap()["lines"][0]["hsnSac"].is_null());

    store
        .set_product_filing_codes(sale.lines[0].product_id, "0101", "NOS")
        .unwrap();
    sale.request_id = Uuid::new_v4();
    sale.place_of_supply = "29".into();
    sale.lines.push(SaleLineInput {
        product_id: sale.lines[0].product_id,
        quantity_milli: 1_000,
        discount_paise: 4_000,
        treatment: SupplyTreatment::Taxable,
    });
    let interstate = store.post_sale(sale).unwrap();
    let prepared = json!(store
        .einvoice_review(request(interstate.id, "411001"))
        .unwrap());
    assert!(prepared["notes"][0]
        .as_str()
        .unwrap()
        .contains("four-digit HSN"));
    let body: Value = serde_json::from_str(prepared["json"].as_str().unwrap()).unwrap();
    assert_eq!(body[0]["BuyerDtls"]["Pos"], "29");
    assert_eq!(body[0]["BuyerDtls"]["Stcd"], "27");
    assert_eq!(body[0]["ItemList"][1]["AssAmt"].to_string(), "0.00");
    assert_eq!(body[0]["ValDtls"]["IgstVal"].to_string(), "9.54");
    assert_eq!(body[0]["ValDtls"]["CgstVal"].to_string(), "0.00");
}

#[test]
fn register_export_includes_documents_beyond_the_workspace_limit() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let date = sale.invoice_date;
    sale.lines[0].quantity_milli = 10;
    for _ in 0..151 {
        sale.request_id = Uuid::new_v4();
        store.post_sale(copy(&sale)).unwrap();
    }

    let recent = json!(store.workspace_period(date, date).unwrap());
    assert_eq!(recent["rows"].as_array().unwrap().len(), 150);
    let exported = json!(store.register(date, date).unwrap());
    let rows = exported.as_array().unwrap();
    assert_eq!(rows.len(), 151);
    let first = rows
        .iter()
        .find(|row| row["reference"] == "SALE/000001")
        .unwrap();
    assert_eq!(first["netPaise"], 40);
    assert_eq!(first["taxPaise"], 8);
}

#[test]
fn auditor_month_end_snapshot_reconciles_posted_books_and_manual_filing_records() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, mut sale) = dated_fixture(&mut store, "2024-04-01", "2024-09-01");
    let month = sale.invoice_date;
    let product = sale.lines[0].product_id;
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    let supplier_id = supplier(&mut store, true);
    let mut purchase = bill(supplier_id, product);
    purchase.bill_date = month;
    let bill = store.post_purchase(purchase).unwrap();
    sale.lines[0].quantity_milli = 1000;
    let invoice = store.post_sale(sale).unwrap();
    let note_date = month.succ_opt().unwrap();
    let note_input = json!({"requestId":Uuid::new_v4(),"billId":bill.id,"reference":"CN-TEST","noteDate":note_date,
        "reason":"Returned damaged stock","lines":[{"position":1,"quantityMilli":1000}]});
    let note = store
        .record_purchase_credit(serde_json::from_value(note_input.clone()).unwrap(), None)
        .unwrap();
    store
        .record_purchase_credit(serde_json::from_value(note_input).unwrap(), Some(note))
        .unwrap();
    store
        .post_payment(PaymentInput {
            request_id: Uuid::new_v4(),
            direction: PaymentDirection::SupplierPayment,
            party_id: supplier_id,
            payment_date: note_date,
            mode: PaymentMode::Bank,
            reference: Some("BANK-TEST".into()),
            allocations: vec![AllocationInput {
                document_id: bill.id,
                amount_paise: 1180,
            }],
        })
        .unwrap();
    let tax = json!({"cgstPaise":90,"sgstPaise":90,"utgstPaise":0,"igstPaise":0});
    for (date, filing) in [
        (note_date, Value::Null),
        (
            "2024-10-20".parse().unwrap(),
            json!({"period":month,"reference":"TEST-3B"}),
        ),
    ] {
        store
            .record_purchase_itc(
                serde_json::from_value(json!({
                    "requestId":Uuid::new_v4(),"billId":bill.id,"date":date,"tax":tax,
                    "reason":"Test supporting records","filing":filing,
                }))
                .unwrap(),
            )
            .unwrap();
    }
    let figures = json!({"outwardTaxPaise":720,"reverseChargePaise":0,"netItcPaise":180,"paidCashPaise":540,"paidItcPaise":180});
    for (form, reference, date, values) in [
        ("gstr1", "TEST-R1", "2024-10-11", Value::Null),
        ("gstr3b", "TEST-3B", "2024-10-20", figures),
    ] {
        store
            .record_gst_filing(
                serde_json::from_value(json!({
                    "month":month,"form":form,"reference":reference,"filedOn":date,"figures":values,
                }))
                .unwrap(),
            )
            .unwrap();
    }
    let auditor = store.grant_auditor("Pack reviewer", "654321").unwrap();
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            auditor.user_id.parse().unwrap(),
            "654321",
        )
        .unwrap();
    let pack = json!(store
        .auditor_pack(
            &owner.company_id,
            PreflightInput {
                month,
                preceding_aggregate_turnover_paise: Some(0),
            },
            Some(month)
        )
        .unwrap());
    assert_eq!(pack["invoices"][0]["id"], json!(invoice.id));
    assert_eq!(
        pack["supplierCredits"][0]["reason"],
        "Returned damaged stock"
    );
    assert_eq!(
        pack["supplierCredits"][0]["billReference"],
        bill.supplier_reference
    );
    assert_eq!(pack["gstr2bPurchases"][1]["kind"], "credit_note");
    assert_eq!(pack["gstr1Filing"]["record"]["reference"], "TEST-R1");
    assert_eq!(
        pack["gstr3bFiling"]["record"]["figures"]["paidCashPaise"],
        540
    );
    assert!(pack["gstr3b"]["details"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["section"] == "claimed_other_itc"));
    assert_eq!(pack["balanceSheet"]["differencePaise"], 0);
}

#[test]
fn auditor_pack_scopes_documents_and_audit_events_to_the_month() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, mut sale) = fixture(&mut store);
    let july = sale.invoice_date;
    let august = NaiveDate::from_ymd_opt(2017, 8, 1).unwrap();
    sale.lines[0].quantity_milli = 1000;
    let july_sale = store.post_sale(copy(&sale)).unwrap();
    sale.request_id = Uuid::new_v4();
    sale.invoice_date = august;
    let august_sale = store.post_sale(sale).unwrap();
    let series = store.create_credit_note_series(august, "CN").unwrap();
    let credit = store
        .post_sales_credit_note(credit_note(
            july_sale.id,
            series,
            august,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 1_000,
            },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    let stamp_event = |stamp: &str| {
        store.db.execute(
            "INSERT INTO audit_events(id,company_id,actor_user_id,action,entity_type,entity_id,created_at,updated_at,device_id)
             SELECT ?1,company_id,actor_user_id,action,entity_type,entity_id,?2,?2,device_id
             FROM audit_events WHERE company_id=?3 LIMIT 1",
            params![Uuid::new_v4().to_string(), stamp, owner.company_id],
        ).unwrap();
    };
    stamp_event("2017-06-30T18:29:59.999Z");
    stamp_event("2017-06-30T18:30:00.000Z");
    stamp_event("2017-07-31T18:29:59.999Z");
    stamp_event("2017-07-31T18:30:00.000Z");
    let pack_input = |month| PreflightInput {
        month,
        preceding_aggregate_turnover_paise: None,
    };
    assert!(store
        .auditor_pack("other-company", pack_input(july), None)
        .is_err());
    let july_pack = json!(store
        .auditor_pack(&owner.company_id, pack_input(july), None)
        .unwrap());
    assert_eq!(july_pack["register"].as_array().unwrap().len(), 1);
    assert_eq!(july_pack["invoices"][0]["id"], json!(july_sale.id));
    assert_eq!(july_pack["auditLog"].as_array().unwrap().len(), 2);
    assert_eq!(
        july_pack["auditLog"][0]["createdAt"],
        "2017-06-30T18:30:00.000Z"
    );

    let august_pack = json!(store
        .auditor_pack(&owner.company_id, pack_input(august), None)
        .unwrap());
    let invoices = august_pack["invoices"].as_array().unwrap();
    assert_eq!(invoices.len(), 2);
    assert!(invoices
        .iter()
        .any(|entry| entry["id"] == json!(august_sale.id)));
    let note = invoices
        .iter()
        .find(|entry| entry["id"] == json!(credit.id))
        .unwrap();
    assert_eq!(note["original"]["invoiceNumber"], july_sale.invoice_number);
    assert_eq!(august_pack["auditLog"].as_array().unwrap().len(), 1);
    assert!(august_pack["preflight"]["previewJson"].is_null());
}

fn balance(store: &Store) -> (i64, i64) {
    store
        .db
        .query_row(
            "SELECT sum(quantity_milli), sum(value_paise) FROM stock_movements",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

#[test]
fn product_barcodes_keep_leading_zeroes_and_are_unique_only_within_the_company() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, sale) = fixture(&mut store);
    let existing = sale.lines[0].product_id;
    store
        .set_product_barcode(existing, Some(" 00000123 ".into()))
        .unwrap();
    let duplicate = store.create_product(ProductInput {
        name: "Another product".into(),
        barcode: Some("00000123".into()),
        sale_price_paise: 1_000,
        gst_bps: 0,
        opening_date: sale.invoice_date,
        opening_milli: 0,
        opening_unit_cost_paise: 0,
    });
    assert!(
        matches!(duplicate, Err(Error::Invalid(message)) if message.contains("already assigned"))
    );
    assert_eq!(
        json!(store.workspace().unwrap())["products"][0]["barcode"],
        "00000123"
    );
    let auditor = store.grant_auditor("Auditor", "678901").unwrap();
    let (other, second_sale) = fixture(&mut store);
    let second = second_sale.lines[0].product_id;
    store
        .set_product_barcode(second, Some("00000123".into()))
        .unwrap();
    assert_eq!(
        json!(store.workspace().unwrap())["products"][0]["barcode"],
        "00000123"
    );
    assert!(store.set_product_barcode(existing, None).is_err());
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            auditor.user_id.parse().unwrap(),
            "678901",
        )
        .unwrap();
    assert!(matches!(
        store.set_product_barcode(existing, None),
        Err(Error::OwnerRequired)
    ));
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            owner.user_id.parse().unwrap(),
            "example-password",
        )
        .unwrap();
    store.set_product_barcode(existing, None).unwrap();
    assert!(json!(store.workspace().unwrap())["products"][0]["barcode"].is_null());
    assert!(store
        .audit_events(20, 0)
        .unwrap()
        .iter()
        .any(|event| event.entity_type == "product" && event.action == "update"));
    assert_ne!(other.company_id, owner.company_id);
}

#[test]
fn stock_counts_review_fifo_cost_and_post_ledger_journal_and_audit_together() {
    use super::stock::StockCountInput;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let sold = store.post_sale(copy(&sale)).unwrap();
    let date = sold
        .invoice_date
        .checked_add_days(chrono::Days::new(2))
        .unwrap();
    let draft = StockCountInput {
        request_id: Uuid::new_v4(),
        product_id: product,
        location_id: None,
        date,
        counted_milli: 1_000,
        unit_cost_paise: None,
        reason: "Damaged stock".into(),
    };
    let cloned = || serde_json::from_value(json!(&draft)).unwrap();
    let preview = store.record_stock_count(cloned(), None).unwrap();
    assert_eq!(preview.value_change_paise, -600);
    assert_eq!(balance(&store), (1_500, 1_800));
    let supplier_id = supplier(&mut store, true);
    store.post_purchase(bill(supplier_id, product)).unwrap();
    assert!(
        matches!(store.record_stock_count(cloned(), Some(preview)), Err(Error::Invalid(message)) if message.contains("since review"))
    );
    assert_eq!(balance(&store), (3_500, 3_800));
    let preview = store.record_stock_count(cloned(), None).unwrap();
    assert_eq!(preview.value_change_paise, -2_800);
    let loss = store.record_stock_count(cloned(), Some(preview)).unwrap();
    assert_eq!(store.record_stock_count(cloned(), None).unwrap(), loss);
    assert_eq!(
        posted_amount(&store, loss.id, "stock_adjustments"),
        (2_800, 0)
    );
    assert_eq!(posted_amount(&store, loss.id, "inventory"), (0, 2_800));
    let gain = StockCountInput {
        request_id: Uuid::new_v4(),
        product_id: product,
        location_id: None,
        date,
        counted_milli: 1_500,
        unit_cost_paise: Some(500),
        reason: "Counted additional stock".into(),
    };
    let preview = store
        .record_stock_count(serde_json::from_value(json!(&gain)).unwrap(), None)
        .unwrap();
    assert_eq!(preview.value_change_paise, 250);
    store.record_stock_count(gain, Some(preview)).unwrap();
    assert_eq!(balance(&store), (1_500, 1_250));
    let pnl = store.profit_and_loss(date, date).unwrap();
    assert_eq!(pnl.expenses_paise, 2_550);
    let rows = json!(store.stock_ledger(product, 0).unwrap());
    assert_eq!(rows[0]["reason"], "Counted additional stock");
    assert_eq!(rows[0]["balanceMilli"], 1_500);
    assert_eq!(rows[1]["valuePaise"], -2_800);
    assert!(store
        .audit_events(30, 0)
        .unwrap()
        .iter()
        .any(|event| event.entity_type == "stock_adjustment"
            && event.reason.as_deref() == Some("Damaged stock")));
    sale.invoice_date = date.pred_opt().unwrap();
    sale.request_id = Uuid::new_v4();
    sale.lines[0].quantity_milli = 500;
    assert!(
        matches!(store.post_sale(sale), Err(Error::Invalid(message)) if message.contains("stock count"))
    );
}

#[test]
fn version_eight_backup_restores_stock_movements_into_the_new_schema() {
    let mut db = Connection::open_in_memory().unwrap();
    let device_id = migrate_to(&mut db, 8).unwrap();
    let mut previous = Store {
        db,
        device_id,
        signed_in: None,
        login_attempts: HashMap::new(),
    };
    let (owner, sale) = dated_fixture_with_product(
        &mut previous,
        "2017-04-01",
        "2017-07-01",
        |store, date| {
            let p = store.begin_posting().unwrap();
            let id = Uuid::new_v4();
            let key = id.to_string();
            let date = date.to_string();
            p.tx.execute(
            "INSERT INTO products(id,company_id,name,sale_price_paise,gst_bps,opening_date,opening_milli,
             opening_unit_cost_paise,created_at,updated_at,device_id) VALUES (?1,?2,'Example item',4000,1800,?3,4000,1200,?4,?4,?5)",
            params![key,p.company(),date,p.stamp,p.device],
        ).unwrap();
            let source = Source {
                location: None,
                kind: "opening_stock",
                id: &key,
                date: &date,
            };
            p.tx.execute(
                "INSERT INTO stock_lots(id,company_id,product_id,received_on,receipt_sequence,
                 received_milli,received_value_paise,remaining_milli,remaining_value_paise,created_at,updated_at,device_id)
                 VALUES (?1,?2,?1,?3,1,4000,4800,4000,4800,?4,?4,?5)",
                params![key,p.company(),date,p.stamp,p.device],
            ).unwrap();
            p.movement(&source, &key, &key, None, 4_000, 4_800).unwrap();
            p.journal(
                &source,
                &[
                    ("inventory", None, 4_800, 0),
                    ("opening_equity", None, 0, 4_800),
                ],
            )
            .unwrap();
            p.tx.commit().unwrap();
            id
        },
    );
    let product = sale.lines[0].product_id;
    let backup = previous.create_backup().unwrap();
    let mut current = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let info = json!(current.inspect_backup(&backup).unwrap());
    assert!(current
        .restore_backup(
            &backup,
            info["checksum"].as_str().unwrap(),
            &std::env::temp_dir()
        )
        .unwrap()
        .is_none());
    current
        .sign_in(
            owner.company_id.parse().unwrap(),
            owner.user_id.parse().unwrap(),
            "example-password",
        )
        .unwrap();
    assert_eq!(balance(&current), (4_000, 4_800));
    let rows = json!(current.stock_ledger(product, 0).unwrap());
    assert_eq!(rows[0]["locationName"], "Main");
}

fn counter(store: &Store) -> i64 {
    store
        .db
        .query_row("SELECT next_number FROM invoice_series", [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn inventory_edits_and_inline_customers_preserve_posted_invoice_details() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    sale.lines[0].quantity_milli = 1000;
    sale.customer_id = Uuid::nil();
    sale.customer_phone = Some("+919876543210".into());
    sale.place_of_supply = "29".into();
    sale.new_customer = Some(CustomerInput {
        name: "Walk-in customer".into(),
        state_code: "29".into(),
        gstin: None,
        billing_address: "Bengaluru".into(),
    });
    let invoice = store.post_sale(copy(&sale)).unwrap();
    assert_eq!(store.post_sale(copy(&sale)).unwrap().id, invoice.id);
    let snapshot = store.sales_invoice(invoice.id).unwrap();
    assert_eq!(snapshot["customer"]["phone"], "+919876543210");
    assert_eq!(snapshot["tax"]["igstPaise"], 720);
    store.update_product_details(product,serde_json::from_value(json!({
        "name":"New stock name","salePricePaise":5000,"gstBps":500,"barcode":"1234","hsn":"0102","uqc":"NOS",
    })).unwrap()).unwrap();
    assert_eq!(store.sales_invoice(invoice.id).unwrap(), snapshot);
    sale.request_id = Uuid::new_v4();
    sale.customer_id = invoice.id;
    sale.new_customer = None;
    let next = store.post_sale(sale).unwrap();
    assert_eq!(next.net_paise, 5000);
    assert_eq!(next.tax_paise, 250);
    assert_eq!(
        store.sales_invoice(next.id).unwrap()["lines"][0]["hsnSac"],
        "0102"
    );
}

#[test]
fn mixed_payment_retries_and_rolls_back_both_legs_on_overpayment() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let invoice = store.post_sale(sale).unwrap();
    let mut input = json!({"cashRequestId":Uuid::new_v4(),"bankRequestId":Uuid::new_v4(),"direction":"customer_receipt",
        "partyId":customer,"documentId":invoice.id,"paymentDate":invoice.invoice_date,
        "cashPaise":100,"bankPaise":invoice.total_paise,"reference":"Split"});
    assert!(store
        .post_mixed_payment(serde_json::from_value(input.clone()).unwrap())
        .is_err());
    assert_eq!(
        store
            .money_book_export(
                MoneyAccount::Cash,
                invoice.invoice_date,
                invoice.invoice_date
            )
            .unwrap()
            .receipts_paise,
        0
    );
    input["bankPaise"] = json!(invoice.total_paise - 100);
    for _ in 0..2 {
        store
            .post_mixed_payment(serde_json::from_value(input.clone()).unwrap())
            .unwrap();
    }
    assert_eq!(
        store
            .money_book_export(
                MoneyAccount::Cash,
                invoice.invoice_date,
                invoice.invoice_date
            )
            .unwrap()
            .receipts_paise,
        100
    );
    assert_eq!(
        store
            .money_book_export(
                MoneyAccount::Bank,
                invoice.invoice_date,
                invoice.invoice_date
            )
            .unwrap()
            .receipts_paise,
        invoice.total_paise - 100
    );
}

#[test]
fn purchase_cancellation_preserves_history_and_allows_corrected_supplier_reference() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let product = sale.lines[0].product_id;
    let original = store.post_purchase(bill(supplier_id, product)).unwrap();
    let date = original.bill_date.succ_opt().unwrap();
    let input = json!({"billId":original.id,"date":date,"reason":null});
    store
        .cancel_purchase_bill(serde_json::from_value(input.clone()).unwrap(), true)
        .unwrap();
    assert_eq!(balance(&store), (6000, 6800));
    for _ in 0..2 {
        store
            .cancel_purchase_bill(serde_json::from_value(input.clone()).unwrap(), false)
            .unwrap();
    }
    assert_eq!(balance(&store), (4000, 4800));
    let balances = |day| {
        store
            .outstanding_documents(
                PaymentDirection::SupplierPayment,
                day,
                Some(supplier_id),
                10,
                0,
            )
            .unwrap()
    };
    assert_eq!(balances(original.bill_date)[0].outstanding_paise, 2360);
    assert!(balances(date).is_empty());
    assert!(store.purchase_itc_register(date).unwrap().is_empty());
    assert!(store
        .reconciliation_purchases(&owner.company_id, original.bill_date, date)
        .unwrap()
        .is_empty());
    assert_eq!(
        store.purchase_bill(original.id).unwrap()["cancellation"]["reason"],
        "Purchase bill cancelled"
    );
    let mut corrected = bill(supplier_id, product);
    corrected.bill_date = date;
    corrected.lines[0].unit_price_paise = 900;
    let corrected = store.post_purchase(corrected).unwrap();
    assert_eq!(corrected.supplier_reference, original.supplier_reference);
    assert_eq!(store.balance_sheet(date).unwrap().difference_paise, 0);
    assert_eq!(store.register(original.bill_date, date).unwrap().len(), 2);
}

#[test]
fn posts_balanced_credit_sale_and_returns_saved_invoice_on_retry() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, input) = fixture(&mut store);
    let posted = store.post_sale(copy(&input)).unwrap();
    assert_eq!(posted.invoice_number, "SALE/000001");
    assert_eq!(
        (posted.net_paise, posted.tax_paise, posted.total_paise),
        (10_000, 1_800, 11_800)
    );
    let snapshot = store.sales_invoice(posted.id).unwrap();
    assert_eq!(snapshot["tax"]["cgstPaise"], 900);
    assert_eq!(snapshot["tax"]["sgstPaise"], 900);
    assert_eq!(snapshot["lines"][0]["costPaise"], 3_000);
    assert_eq!(balance(&store), (1_500, 1_800));
    let totals: (i64, i64, i64) = store
        .db
        .query_row(
            "SELECT sum(debit_paise), sum(credit_paise), count(*) FROM journal_lines
         WHERE source_type='sales_invoice' AND source_id=?",
            [posted.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(totals, (14_800, 14_800, 6));
    assert_eq!(
        store.post_sale(copy(&input)).unwrap().invoice_number,
        posted.invoice_number
    );
    let mut changed = copy(&input);
    changed.lines[0].quantity_milli = 1_000;
    assert!(store
        .post_sale(changed)
        .unwrap_err()
        .to_string()
        .contains("request ID"));
    assert_eq!(counter(&store), 2);
    let audit = store.audit_events(30, 0).unwrap();
    assert_eq!(
        audit
            .iter()
            .filter(|event| event.entity_type == "sales_invoice")
            .count(),
        1
    );
}

#[test]
fn failed_write_rolls_back_stock_journal_audit_and_series() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, input) = fixture(&mut store);
    let mut oversold = copy(&input);
    oversold.lines.push(SaleLineInput {
        product_id: input.lines[0].product_id,
        quantity_milli: 2_500,
        discount_paise: 0,
        treatment: SupplyTreatment::Taxable,
    });
    assert!(store
        .post_sale(oversold)
        .unwrap_err()
        .to_string()
        .contains("insufficient stock"));
    assert_eq!(balance(&store), (4_000, 4_800));

    store
        .db
        .execute_batch(
            "CREATE TRIGGER fail_sale_audit BEFORE INSERT ON audit_events
         WHEN NEW.entity_type='sales_invoice' BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
    assert!(store.post_sale(copy(&input)).is_err());
    assert_eq!(counter(&store), 1);
    assert_eq!(balance(&store), (4_000, 4_800));
    for table in ["sales_invoices", "sales_lines"] {
        assert_eq!(
            store
                .db
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    let posted_lines: i64 = store
        .db
        .query_row(
            "SELECT count(*) FROM journal_lines WHERE source_type='sales_invoice'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(posted_lines, 0);

    store
        .db
        .execute_batch("DROP TRIGGER fail_sale_audit;")
        .unwrap();
    assert_eq!(
        store.post_sale(input).unwrap().invoice_number,
        "SALE/000001"
    );
}

#[test]
fn blocks_sales_in_locked_periods_and_for_auditors() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, input) = fixture(&mut store);
    let month = input.invoice_date;
    let auditor = store.grant_auditor("Auditor", "678901").unwrap();
    let period = store.create_filing_period(month).unwrap();
    store
        .db
        .execute(
            "UPDATE filing_periods SET gstr1_exported_at=?1 WHERE id=?2",
            params![now(), period.id],
        )
        .unwrap();
    store.mark_period_filed(month).unwrap();
    assert!(store
        .post_sale(copy(&input))
        .unwrap_err()
        .to_string()
        .contains("locked"));
    assert_eq!(counter(&store), 1);
    store.unlock_period(month, "Record missing sale").unwrap();
    store
        .sign_in(
            Uuid::parse_str(&owner.company_id).unwrap(),
            Uuid::parse_str(&auditor.user_id).unwrap(),
            "678901",
        )
        .unwrap();
    assert!(matches!(store.post_sale(input), Err(Error::OwnerRequired)));
    assert_eq!(balance(&store), (4_000, 4_800));
}

#[test]
fn concurrent_connections_allocate_consecutive_numbers() {
    let path = std::env::temp_dir().join(format!("ledgerlit-sale-test-{}.sqlite", Uuid::new_v4()));
    let mut first = Store::open(&path).unwrap();
    let (owner, mut input) = fixture(&mut first);
    input.lines[0].quantity_milli = 1_000;
    let mut second_input = copy(&input);
    second_input.request_id = Uuid::new_v4();
    let mut second = Store::open(&path).unwrap();
    second
        .sign_in(
            Uuid::parse_str(&owner.company_id).unwrap(),
            Uuid::parse_str(&owner.user_id).unwrap(),
            "example-password",
        )
        .unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let first_barrier = Arc::clone(&barrier);
    let first_post = std::thread::spawn(move || {
        first_barrier.wait();
        first.post_sale(input)
    });
    barrier.wait();
    let second_post = second.post_sale(second_input);
    let mut numbers = [
        first_post.join().unwrap().unwrap().invoice_number,
        second_post.unwrap().invoice_number,
    ];
    numbers.sort();
    assert_eq!(numbers, ["SALE/000001", "SALE/000002"]);
    assert_eq!(counter(&second), 3);
    assert_eq!(balance(&second), (2_000, 2_400));
    drop(second);
    std::fs::remove_file(path).unwrap();
}

fn supplier(store: &mut Store, registered: bool) -> Uuid {
    store
        .create_supplier(SupplierInput {
            name: "Supplier".into(),
            state_code: "27".into(),
            billing_address: "Address".into(),
            gstin: registered.then(|| "27AAPFU0939F2ZU".into()),
        })
        .unwrap()
}

fn bill(supplier_id: Uuid, product_id: Uuid) -> PurchaseInput {
    PurchaseInput {
        request_id: Uuid::new_v4(),
        supplier_id,
        supplier_reference: "INV/001".into(),
        bill_date: NaiveDate::from_ymd_opt(2017, 7, 2).unwrap(),
        due_date: None,
        place_of_supply: "27".into(),
        local_tax: LocalTax::Sgst,
        reverse_charge: false,
        location_id: None,
        branch_id: None,
        lines: vec![PurchaseLineInput {
            product_id,
            quantity_milli: 2_000,
            unit_price_paise: 1_000,
            discount_paise: 0,
            gst_bps: 1_800,
            itc_status: ItcStatus::Eligible,
            supplier_batch_number: None,
            expiry_date: None,
        }],
    }
}

#[test]
fn supplier_history_keeps_posted_prices_and_cancellations_at_the_report_date() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let selected_supplier = supplier(&mut store, true);
    let other_supplier = store.create_supplier(SupplierInput {
        name: "Other supplier".into(),
        state_code: "27".into(),
        billing_address: "Address".into(),
        gstin: None,
    }).unwrap();
    let product = sale.lines[0].product_id;
    let first = store.post_purchase(bill(selected_supplier, product)).unwrap();
    let mut other = bill(other_supplier, product);
    other.lines[0].gst_bps = 0;
    store.post_purchase(other).unwrap();
    let mut next = bill(selected_supplier, product);
    next.bill_date = first.bill_date.succ_opt().unwrap();
    next.supplier_reference = "INV/002".into();
    next.lines[0].unit_price_paise = 1_300;
    next.lines[0].discount_paise = 100;
    let next = store.post_purchase(next).unwrap();
    let cancellation = next.bill_date.succ_opt().unwrap();
    store.cancel_purchase_bill(serde_json::from_value(json!({
        "billId": next.id, "date": cancellation, "reason": "Supplier voided bill"
    })).unwrap(), false).unwrap();

    let same_day = json!(store.supplier_purchase_history(selected_supplier, next.bill_date).unwrap());
    assert_eq!(same_day.as_array().unwrap().len(), 2);
    assert_eq!(same_day[0]["billId"], json!(next.id));
    assert_eq!(same_day[0]["unitPricePaise"], 1300);
    assert_eq!(same_day[0]["netPaise"], 2500);
    assert_eq!(same_day[0]["quantityMilli"], 2000);
    assert!(same_day[0]["cancellationDate"].is_null());

    let after = json!(store.supplier_purchase_history(selected_supplier, cancellation).unwrap());
    assert_eq!(after[0]["cancellationDate"], json!(cancellation));
    assert_eq!(after[1]["billId"], json!(first.id));
    assert_eq!(after[1]["unitPricePaise"], 1000);
    assert_eq!(after[1]["payablePaise"], first.payable_paise);
    assert!(store.supplier_purchase_history(Uuid::new_v4(), cancellation).is_err());
}

#[test]
fn repeat_purchase_is_saved_without_stock_or_payable_changes_until_posting() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let product = sale.lines[0].product_id;
    let mut original = bill(supplier_id, product);
    original.due_date = original.bill_date.succ_opt();
    original.lines[0].discount_paise = 100;
    original.lines[0].supplier_batch_number = Some("OLD-BATCH".into());
    original.lines[0].expiry_date = Some("2018-01-01".parse().unwrap());
    let posted = store.post_purchase(purchase_copy(&original)).unwrap();
    let books = |store: &Store| {
        let counts: (i64, i64, i64) = store.db.query_row(
            "SELECT (SELECT count(*) FROM purchase_bills),
                    (SELECT count(*) FROM journal_lines),
                    (SELECT count(*) FROM audit_events)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).unwrap();
        (balance(store), counts)
    };
    let before = books(&store);
    let draft = json!(store.repeat_purchase_draft(posted.id).unwrap());
    let id = draft["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    assert_eq!(books(&store), before);
    assert_eq!(draft["kind"], "purchase");
    let form = &draft["data"];
    assert_eq!(form["partyId"], json!(supplier_id));
    assert_eq!(form["date"], "");
    assert_eq!(form["reference"], "");
    for cleared in ["dueDate", "replacementReference", "correctionOriginalId"] {
        assert!(form[cleared].is_null());
    }
    let item = &form["lines"][0];
    assert_eq!(item["productId"], json!(product));
    assert_eq!(item["quantity"], "2.000");
    assert_eq!(item["price"], "10.00");
    assert_eq!(item["discount"], "1.00");
    assert!(item["supplierBatchNumber"].is_null());
    assert!(item["expiryDate"].is_null());
    assert_eq!(json!(store.transaction_draft(id).unwrap()), draft);
    let mut next = purchase_copy(&original);
    next.request_id = id;
    next.supplier_reference.clear();
    next.due_date = None;
    next.lines[0].supplier_batch_number = None;
    next.lines[0].expiry_date = None;
    assert!(store.post_purchase_transaction(purchase_copy(&next), Some(1)).is_err());
    assert_eq!(books(&store), before);
    assert!(store.transaction_draft(id).is_ok());
    next.supplier_reference = "INV/REPEAT".into();
    let repeated = store.post_purchase_transaction(next, Some(1)).unwrap();
    assert_eq!(repeated.payable_paise, posted.payable_paise);
    let ((quantity, _), (bills, journal, _)) = before;
    let ((new_quantity, _), (new_bills, new_journal, _)) = books(&store);
    assert_eq!(new_quantity, quantity + 2_000);
    assert_eq!(new_bills, bills + 1);
    assert!(new_journal > journal);
    assert!(store.transaction_draft(id).is_err());
}

#[test]
fn batch_counts_reconcile_offsetting_quantities_and_write_off_only_the_selected_warehouse_batch() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let year = if today.month() < 4 {
        today.year() - 1
    } else {
        today.year()
    };
    let start = NaiveDate::from_ymd_opt(year, 4, 1).unwrap();
    let (_, sale) = dated_fixture_with_product(
        &mut store,
        &start.to_string(),
        &today.to_string(),
        |store, date| {
            store
                .create_product(ProductInput {
                    name: "Batch count item".into(),
                    barcode: None,
                    sale_price_paise: 4000,
                    gst_bps: 1800,
                    opening_date: date,
                    opening_milli: 0,
                    opening_unit_cost_paise: 0,
                })
                .unwrap()
        },
    );
    let product = sale.lines[0].product_id;
    let vendor = supplier(&mut store, true);
    for (reference, number, units, cost, expiry) in [
        (
            "OLDEST",
            "REUSED",
            4000,
            1000,
            Some(today - chrono::Days::new(1)),
        ),
        (
            "CURRENT",
            "REUSED",
            3000,
            2500,
            Some(today + chrono::Days::new(30)),
        ),
        ("UNDATED", "DAMAGED", 1000, 1500, None),
    ] {
        let mut purchase = bill(vendor, product);
        purchase.bill_date = today;
        purchase.supplier_reference = reference.into();
        purchase.lines[0].quantity_milli = units;
        purchase.lines[0].unit_price_paise = cost;
        purchase.lines[0].supplier_batch_number = Some(number.into());
        purchase.lines[0].expiry_date = expiry;
        store.post_purchase(purchase).unwrap();
    }
    let depot = store.add_stock_location("Batch Depot").unwrap();
    let transfer = |store: &mut Store, from, to, units| {
        store.post_stock_transfer(serde_json::from_value(json!({
            "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":from,"toLocationId":to,
            "date":today,"quantityMilli":units,"reason":"Batch count test transfer",
        })).unwrap()).unwrap();
    };
    transfer(&mut store, None, Some(depot), 1000);
    transfer(&mut store, Some(depot), None, 500);
    let batch = |store: &Store, location, reference| {
        json!(store.warehouse_batches(location, true).unwrap())["batches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|batch| batch["purchaseReference"] == reference)
            .unwrap()
            .clone()
    };
    let edit = |batch: Value, kind, quantity, unit_cost| {
        json!({
            "adjustmentId":Uuid::new_v4(),"batchId":batch["batchId"],"expected":batch["state"],"kind":kind,
            "quantityMilli":quantity,"unitCostPaise":unit_cost,
        })
    };
    let input = |rows| json!({"requestId":Uuid::new_v4(),"locationId":null,"rows":rows});
    let count_edits = |store: &Store| {
        input(vec![
            edit(batch(store, None, "OLDEST"), "count", 3000, None),
            edit(batch(store, None, "CURRENT"), "count", 3500, Some(2500)),
        ])
    };
    let request = count_edits(&store);
    let preview = |store: &mut Store, input: Value| {
        json!(store
            .record_batch_adjustments(serde_json::from_value(input).unwrap(), None)
            .unwrap())
    };
    let post = |store: &mut Store, input: Value, review: Value| {
        store.record_batch_adjustments(
            serde_json::from_value(input).unwrap(),
            Some(serde_json::from_value(review).unwrap()),
        )
    };
    let stage = preview(&mut store, request.clone());
    assert_eq!(stage["valueChangePaise"], 750);
    assert_eq!(
        batch(&store, None, "OLDEST")["state"]["quantityMilli"],
        3500
    );
    transfer(&mut store, None, Some(depot), 100);
    transfer(&mut store, Some(depot), None, 100);
    assert!(post(&mut store, request, stage).is_err());
    use super::quotations::QuoteStatus;
    let quote = json!(store.save_quotation(None, None, serde_json::from_value(json!({
        "customerId":sale.customer_id,"placeOfSupply":"27","localTax":"sgst","validUntil":today,"terms":"",
        "lines":[{"productId":product,"quantityMilli":7500,"unitPricePaise":4000,"discountPaise":0,"treatment":"taxable"}]
    })).unwrap()).unwrap());
    let quote_id = quote["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    store
        .set_quote_status(quote_id, 1, QuoteStatus::Sent)
        .unwrap();
    store
        .set_quote_status(quote_id, 2, QuoteStatus::Accepted)
        .unwrap();
    let order = Uuid::new_v4();
    store
        .confirm_sales_order(
            serde_json::from_value(json!({
                "id":order,"quotationId":quote_id,"locationId":null,"expiresOn":today
            }))
            .unwrap(),
        )
        .unwrap();
    let request = count_edits(&store);
    let stage = preview(&mut store, request.clone());
    let before = balance(&store);
    store
        .db
        .execute_batch(
            "CREATE TRIGGER fail_batch_run_audit BEFORE INSERT ON audit_events
        WHEN NEW.entity_type='batch_stock_count' BEGIN SELECT RAISE(ABORT,'test failure'); END;",
        )
        .unwrap();
    assert!(post(&mut store, request.clone(), stage.clone()).is_err());
    assert_eq!(balance(&store), before);
    store
        .db
        .execute_batch("DROP TRIGGER fail_batch_run_audit")
        .unwrap();
    assert_eq!(
        json!(post(&mut store, request.clone(), stage.clone()).unwrap()),
        stage
    );
    assert_eq!(
        json!(post(&mut store, request, stage.clone()).unwrap()),
        stage
    );
    assert_eq!(balance(&store), (before.0, before.1 + 750));
    assert_eq!(
        batch(&store, None, "CURRENT")["state"]["quantityMilli"],
        3500
    );
    assert_eq!(
        batch(&store, Some(depot), "OLDEST")["state"]["quantityMilli"],
        500
    );

    let invalid = input(vec![edit(
        batch(&store, None, "CURRENT"),
        "expired",
        500,
        None,
    )]);
    assert!(store
        .record_batch_adjustments(serde_json::from_value(invalid).unwrap(), None)
        .is_err());
    let write = input(vec![
        edit(batch(&store, None, "OLDEST"), "expired", 3000, None),
        edit(batch(&store, None, "UNDATED"), "damaged", 250, None),
    ]);
    assert!(store
        .record_batch_adjustments(serde_json::from_value(write.clone()).unwrap(), None)
        .is_err());
    store.cancel_sales_order(order).unwrap();
    let reviewed = preview(&mut store, write.clone());
    assert_eq!(reviewed["valueChangePaise"], -3375);
    post(&mut store, write, reviewed).unwrap();
    assert_eq!(batch(&store, None, "OLDEST")["state"]["quantityMilli"], 0);
    assert_eq!(
        batch(&store, None, "CURRENT")["state"]["quantityMilli"],
        3500
    );
    assert_eq!(
        batch(&store, None, "UNDATED")["state"]["quantityMilli"],
        750
    );
    assert_eq!(
        batch(&store, Some(depot), "OLDEST")["state"]["quantityMilli"],
        500
    );
    let ledger = json!(store.stock_ledger(product, 0).unwrap());
    assert!(ledger.as_array().unwrap().iter().any(|row| row["reason"]
        .as_str()
        .is_some_and(|text| text.contains("Expired stock write-off") && text.contains("OLDEST"))));
    assert_eq!(store.balance_sheet(today).unwrap().difference_paise, 0);
}

#[test]
fn expiry_picks_prefer_dates_exclude_expired_stock_and_preserve_the_issued_batch() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let year = if today.month() < 4 {
        today.year() - 1
    } else {
        today.year()
    };
    let start = NaiveDate::from_ymd_opt(year, 4, 1).unwrap();
    let (_, sale) = dated_fixture(&mut store, &start.to_string(), &today.to_string());
    let product = sale.lines[0].product_id;
    let supplier_id = supplier(&mut store, true);
    let day = chrono::Days::new;
    for (number, quantity, price, expiry) in [
        ("EXPIRED", 3000, 2000, today - day(1)),
        ("LATER", 3000, 2400, today + day(60)),
        ("FIRST", 2000, 1800, today + day(4)),
    ] {
        let mut purchase = bill(supplier_id, product);
        purchase.bill_date = today;
        purchase.supplier_reference = format!("P-{number}");
        purchase.lines[0].quantity_milli = quantity;
        purchase.lines[0].unit_price_paise = price;
        purchase.lines[0].supplier_batch_number = Some(number.into());
        purchase.lines[0].expiry_date = Some(expiry);
        store.post_purchase(purchase).unwrap();
    }
    let suggest = |store: &Store, quantities: &[i64], order: Option<Uuid>| {
        json!(store.suggest_stock_picks(serde_json::from_value(json!({
            "locationId":null,"date":today,"salesOrderId":order,
            "lines":quantities.iter().map(|qty| json!({"productId":product,"quantityMilli":qty})).collect::<Vec<_>>(),
        })).unwrap()).unwrap())
    };
    let plan = suggest(&store, &[2500, 2700], None);
    assert_eq!(plan[0]["expiredMilli"], 3000);
    assert_eq!(plan[0]["picks"][0]["supplierBatchNumber"], "FIRST");
    assert_eq!(plan[0]["picks"][0]["quantityMilli"], 2000);
    assert_eq!(plan[0]["picks"][1]["supplierBatchNumber"], "LATER");
    assert_eq!(plan[1]["picks"][0]["quantityMilli"], 2500);
    assert!(plan[1]["picks"][1]["expiryDate"].is_null());
    let selections = |picks: &Value| {
        picks
            .as_array()
            .unwrap()
            .iter()
            .map(|pick| json!({"lotId":pick["lotId"],"quantityMilli":pick["quantityMilli"]}))
            .collect::<Vec<_>>()
    };
    let mut request = json!(sale);
    let line = request["lines"][0].clone();
    request["lines"] = json!([line.clone(), line]);
    request["lines"][0]["quantityMilli"] = json!(2500);
    request["lines"][1]["quantityMilli"] = json!(2700);
    request["expiryPicks"] = json!([selections(&plan[0]["picks"]), selections(&plan[1]["picks"])]);
    let invoice = store
        .post_sale(serde_json::from_value(request.clone()).unwrap())
        .unwrap();
    assert_eq!(
        store
            .post_sale(serde_json::from_value(request).unwrap())
            .unwrap()
            .id,
        invoice.id
    );
    let snapshot = store.sales_invoice(invoice.id).unwrap();
    assert_eq!(
        snapshot["lines"][0]["pickedLots"][0]["supplierBatchNumber"],
        "FIRST"
    );
    assert_eq!(
        posted_amount(&store, invoice.id, "cost_of_goods_sold"),
        (11040, 0)
    );

    let series = store.create_credit_note_series(today, "PICK-CN").unwrap();
    let credit = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            today,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 1000,
            },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    assert_eq!(credit.stock_restored_paise, 1800);
    let return_pick = suggest(&store, &[1000], None);
    assert_eq!(return_pick[0]["picks"][0]["supplierBatchNumber"], "FIRST");
    let depot = store.add_stock_location("Picking Depot").unwrap();
    let mut transfer_picks = selections(&return_pick[0]["picks"]);
    transfer_picks[0]["quantityMilli"] = json!(500);
    let transfer = |id, quantity, picks| {
        serde_json::from_value(json!({
        "requestId":id,"productId":product,"fromLocationId":null,"toLocationId":depot,
        "date":today,"quantityMilli":quantity,"reason":"Expiry picking test","expiryPicks":picks,
    })).unwrap()
    };
    let movement = json!(store
        .post_stock_transfer(transfer(Uuid::new_v4(), 500, transfer_picks))
        .unwrap());
    assert_eq!(movement["valuePaise"], 900);
    assert_eq!(movement["pickedLots"][0]["supplierBatchNumber"], "FIRST");
    let depot_expiry = json!(store.expiring_stock(Some(depot.to_string()), None).unwrap());
    assert_eq!(depot_expiry["rows"][0]["expiryDate"], json!(today + day(4)));
    assert!(store
        .post_stock_transfer(transfer(
            Uuid::new_v4(),
            1000,
            selections(&return_pick[0]["picks"])
        ))
        .is_err());
    let expired_id: String = store.db.query_row(
        "SELECT l.id FROM stock_lots l JOIN supplier_stock_batches b ON b.purchase_line_id=l.supplier_batch_line_id
         WHERE b.supplier_batch_number='EXPIRED'", [], |r| r.get(0),
    ).unwrap();
    assert!(store
        .post_stock_transfer(transfer(
            Uuid::new_v4(),
            500,
            vec![json!({"lotId":expired_id,"quantityMilli":500})]
        ))
        .is_err());

    use super::quotations::QuoteStatus;
    let quote = json!(store.save_quotation(None, None, serde_json::from_value(json!({
        "customerId":sale.customer_id,"placeOfSupply":"27","localTax":"sgst","validUntil":today,"terms":"",
        "lines":[{"productId":product,"quantityMilli":3500,"unitPricePaise":4000,"discountPaise":0,"treatment":"taxable"}]
    })).unwrap()).unwrap());
    let quote_id = quote["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    store
        .set_quote_status(quote_id, 1, QuoteStatus::Sent)
        .unwrap();
    store
        .set_quote_status(quote_id, 2, QuoteStatus::Accepted)
        .unwrap();
    let order_id = Uuid::new_v4();
    store
        .confirm_sales_order(
            serde_json::from_value(json!({
                "id":order_id,"quotationId":quote_id,"locationId":null,"expiresOn":today
            }))
            .unwrap(),
        )
        .unwrap();
    assert_eq!(suggest(&store, &[1000], None)[0]["availableMilli"], 800);
    assert_eq!(
        suggest(&store, &[1000], Some(order_id))[0]["availableMilli"],
        4300
    );
    assert_eq!(store.balance_sheet(today).unwrap().difference_paise, 0);
}

#[test]
fn warehouse_stock_count_saves_progress_recounts_changed_items_and_posts_atomically() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let year = if today.month() < 4 {
        today.year() - 1
    } else {
        today.year()
    };
    let fiscal_start = NaiveDate::from_ymd_opt(year, 4, 1).unwrap();
    let (_, sale) = dated_fixture(&mut store, &fiscal_start.to_string(), &today.to_string());
    let first = sale.lines[0].product_id;
    let make = |store: &mut Store, name: &str, quantity| {
        store
            .create_product(ProductInput {
                name: name.into(),
                barcode: None,
                sale_price_paise: 4000,
                gst_bps: 1800,
                opening_date: today,
                opening_milli: quantity,
                opening_unit_cost_paise: 1200,
            })
            .unwrap()
    };
    let second = make(&mut store, "Second count item", 2000);
    let zero = make(&mut store, "Zero count item", 0);
    let depot = store.add_stock_location("Count Depot").unwrap();
    let id = Uuid::new_v4();
    let started = json!(store.start_warehouse_stock_count(id, None).unwrap());
    assert_eq!(
        json!(store.start_warehouse_stock_count(id, None).unwrap()),
        started
    );
    assert_eq!(started["itemCount"], 3);
    assert_eq!(started["countedItems"], 0);
    let save = |store: &mut Store, revision, lines| {
        store.save_warehouse_stock_count(
            serde_json::from_value(json!({"id":id,"revision":revision,"lines":lines})).unwrap(),
        )
    };
    let edit = |product, quantity, unit_cost| json!({"productId":product,"countedMilli":quantity,"unitCostPaise":unit_cost});
    let saved = json!(save(
        &mut store,
        1,
        vec![edit(first, 3000, None), edit(second, 2500, Some(2000))]
    )
    .unwrap());
    assert_eq!(saved["countedItems"], 2);
    assert!(store.review_warehouse_stock_count(id, 2).is_err());
    let saved = json!(save(&mut store, 2, vec![edit(zero, 0, None)]).unwrap());
    assert_eq!(saved["countedItems"], 3);
    assert!(save(&mut store, 2, vec![edit(zero, 100, None)]).is_err());

    let transfer = |store: &mut Store, from, to| {
        store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":first,"fromLocationId":from,"toLocationId":to,
        "date":today,"quantityMilli":1000,"reason":"Movement during physical count"
    })).unwrap()).unwrap()
    };
    transfer(&mut store, None, Some(depot));
    transfer(&mut store, Some(depot), None);
    let added = make(&mut store, "New catalog item", 0);
    assert!(store.review_warehouse_stock_count(id, 3).is_err());
    let refreshed = json!(store.refresh_warehouse_stock_count(id, 3).unwrap());
    assert_eq!(refreshed["itemCount"], 4);
    assert_eq!(refreshed["countedItems"], 2);
    let lookup = |snapshot: &Value, id| {
        snapshot["lines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["productId"] == json!(id))
            .unwrap()["countedMilli"]
            .clone()
    };
    assert!(lookup(&refreshed, first).is_null());
    assert_eq!(lookup(&refreshed, second), 2500);
    save(
        &mut store,
        4,
        vec![edit(first, 3000, None), edit(added, 0, None)],
    )
    .unwrap();
    let snapshot = |store: &Store| {
        store.db.query_row(
        "SELECT (SELECT count(*) FROM stock_adjustments),(SELECT count(*) FROM stock_movements),
         (SELECT count(*) FROM journal_lines),(SELECT sum(remaining_milli) FROM stock_lots)",
        [], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?,r.get::<_, i64>(2)?,r.get::<_, i64>(3)?)),
    ).unwrap()
    };
    let before = snapshot(&store);
    let review = json!(store.review_warehouse_stock_count(id, 5).unwrap());
    assert_eq!(review["review"]["adjustments"].as_array().unwrap().len(), 2);
    assert_eq!(review["review"]["valueChangePaise"], -200);
    assert_eq!(snapshot(&store), before);
    assert!(store.post_warehouse_stock_count(id, 5).is_err());
    store.db.execute_batch("CREATE TRIGGER fail_warehouse_audit BEFORE INSERT ON audit_events
        WHEN NEW.entity_type='warehouse_stock_count' BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
    assert!(store.post_warehouse_stock_count(id, 6).is_err());
    assert_eq!(snapshot(&store), before);
    assert!(json!(store.warehouse_stock_count(id).unwrap())["postedOn"].is_null());
    store
        .db
        .execute_batch("DROP TRIGGER fail_warehouse_audit")
        .unwrap();
    let posted = json!(store.post_warehouse_stock_count(id, 6).unwrap());
    assert_eq!(posted["postedOn"], json!(today));
    assert_eq!(snapshot(&store).0, before.0 + 2);
    assert_eq!(snapshot(&store).3, before.3 - 500);
    assert_eq!(
        json!(store.post_warehouse_stock_count(id, 6).unwrap()),
        posted
    );
    assert_eq!(snapshot(&store).0, before.0 + 2);
    assert!(save(&mut store, 7, vec![edit(zero, 100, None)]).is_err());
    assert_eq!(store.balance_sheet(today).unwrap().difference_paise, 0);
}

#[test]
fn supplier_batches_track_expiring_stock_across_transfers_and_returns_with_optional_dates() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let year = if today.month() < 4 {
        today.year() - 1
    } else {
        today.year()
    };
    let start = NaiveDate::from_ymd_opt(year, 4, 1).unwrap();
    let (_, mut sale) = dated_fixture_with_product(
        &mut store,
        &start.to_string(),
        &today.to_string(),
        |store, date| {
            store
                .create_product(ProductInput {
                    name: "Dated stock".into(),
                    barcode: None,
                    sale_price_paise: 4000,
                    gst_bps: 1800,
                    opening_date: date,
                    opening_milli: 0,
                    opening_unit_cost_paise: 0,
                })
                .unwrap()
        },
    );
    let product = sale.lines[0].product_id;
    let supplier_id = supplier(&mut store, true);
    let day = chrono::Days::new;
    let near = today + day(7);
    let mut buy = |reference: &str, batch: Option<&str>, expires, quantity| {
        let mut input = bill(supplier_id, product);
        input.bill_date = today;
        input.supplier_reference = reference.into();
        input.lines[0].quantity_milli = quantity;
        input.lines[0].supplier_batch_number = batch.map(str::to_owned);
        input.lines[0].expiry_date = expires;
        let retry = serde_json::from_value(json!(input)).unwrap();
        let receipt = store.post_purchase(input).unwrap();
        assert_eq!(store.post_purchase(retry).unwrap().id, receipt.id);
        receipt
    };
    let first = buy("EXP-1", Some("  MIX-001  "), Some(near), 4000);
    let expired = buy("EXP-2", Some("MIX-002"), Some(today - day(1)), 1000);
    buy("EXP-3", Some("BATCH-ONLY"), None, 2000);
    buy("EXP-4", None, None, 1000);
    buy("EXP-5", None, Some(today), 1000);
    buy("EXP-6", Some("LATER"), Some(today + day(31)), 1000);
    let fields = store
        .db
        .query_row(
            "SELECT json_extract(snapshot_json,'$.lines[0].supplierBatchNumber'),
        json_extract(snapshot_json,'$.lines[0].expiryDate') FROM purchase_bills WHERE id=?1",
            [first.id.to_string()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .unwrap();
    assert_eq!(fields, ("MIX-001".into(), near.to_string()));

    let depot = store.add_stock_location("Expiry Depot").unwrap();
    store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":null,"toLocationId":depot,
        "date":today,"quantityMilli":1500,"reason":"Expiry test transfer"
    })).unwrap()).unwrap();
    assert_eq!(store.expiry_alert_count().unwrap(), 4);
    sale.location_id = Some(depot);
    sale.lines[0].quantity_milli = 1500;
    let invoice = store.post_sale(sale).unwrap();
    assert_eq!(store.expiry_alert_count().unwrap(), 3);
    let series = store.create_credit_note_series(today, "EXP-CN").unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            today,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 500,
            },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    let depot_report = json!(store.expiring_stock(Some(depot.to_string()), None).unwrap());
    let rows = depot_report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["supplierBatchNumber"], "MIX-001");
    assert_eq!(rows[0]["purchaseReference"], "EXP-1");
    assert_eq!(rows[0]["onHandMilli"], 500);
    assert_eq!(rows[0]["expiryDate"], json!(near));
    assert_eq!(store.expiry_alert_count().unwrap(), 4);
    let all = json!(store.expiring_stock(None, Some(31)).unwrap());
    assert_eq!(all["rows"].as_array().unwrap().len(), 5);
    assert_eq!(all["rows"][0]["supplierBatchNumber"], "MIX-002");
    let main = json!(store.expiring_stock(Some(String::new()), Some(0)).unwrap());
    assert_eq!(main["rows"].as_array().unwrap().len(), 2);
    assert!(main["rows"][1]["supplierBatchNumber"].is_null());
    assert!(store.expiring_stock(None, Some(366)).is_err());
    assert!(store
        .expiring_stock(Some(Uuid::new_v4().to_string()), None)
        .is_err());

    store
        .cancel_purchase_bill(
            serde_json::from_value(json!({
                "billId":expired.id,"date":today,"reason":"Expired goods sent back"
            }))
            .unwrap(),
            false,
        )
        .unwrap();
    assert_eq!(store.expiry_alert_count().unwrap(), 3);
}

#[test]
fn reorder_drafts_group_by_supplier_and_warehouse_without_posting_stock_or_accounts() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let second = store
        .create_product(ProductInput {
            name: "Second item".into(),
            barcode: None,
            sale_price_paise: 4000,
            gst_bps: 1800,
            opening_date: sale.invoice_date,
            opening_milli: 0,
            opening_unit_cost_paise: 0,
        })
        .unwrap();
    let supplier_a = supplier(&mut store, true);
    let supplier_b = store
        .create_supplier(SupplierInput {
            name: "Second supplier".into(),
            state_code: "27".into(),
            gstin: None,
            billing_address: "Example address".into(),
        })
        .unwrap();
    let depot = store.add_stock_location("Draft Depot").unwrap();
    store.post_purchase(bill(supplier_a, product)).unwrap();
    for (product, location, supplier, minimum) in [
        (product, None, supplier_a, 7000),
        (second, None, supplier_a, 1300),
        (product, Some(depot), supplier_a, 1600),
        (second, Some(depot), supplier_b, 1000),
    ] {
        store.set_reorder_policy(serde_json::from_value(json!({
            "productId":product,"locationId":location,"supplierId":supplier,"minimumMilli":minimum,"leadDays":null
        })).unwrap()).unwrap();
    }
    let selections = vec![
        json!({"productId":product,"locationId":null,"supplierId":supplier_a,"suggestedMilli":1000}),
        json!({"productId":second,"locationId":null,"supplierId":supplier_a,"suggestedMilli":1300}),
        json!({"productId":product,"locationId":depot,"supplierId":supplier_a,"suggestedMilli":1600}),
        json!({"productId":second,"locationId":depot,"supplierId":supplier_b,"suggestedMilli":1000}),
    ];
    let request_id = Uuid::new_v4();
    let input = |selections| {
        serde_json::from_value(json!({"requestId":request_id,"selections":selections})).unwrap()
    };
    let snapshot = |store: &Store| {
        store
            .db
            .query_row(
                "SELECT (SELECT count(*) FROM purchase_bills),(SELECT count(*) FROM journal_lines),
         (SELECT count(*) FROM stock_movements),(SELECT sum(remaining_milli) FROM stock_lots)",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .unwrap()
    };
    let before = snapshot(&store);
    let mut stale = selections.clone();
    stale[0]["suggestedMilli"] = json!(999);
    assert!(store
        .create_purchase_order_drafts(input(stale.clone()))
        .is_err());
    store
        .db
        .execute_batch(
            "CREATE TRIGGER fail_second_draft BEFORE INSERT ON draft_purchase_orders
         WHEN NEW.number=2 BEGIN SELECT RAISE(ABORT,'test failure'); END;",
        )
        .unwrap();
    assert!(store
        .create_purchase_order_drafts(input(selections.clone()))
        .is_err());
    assert!(store.purchase_order_drafts().unwrap().is_empty());
    store
        .db
        .execute_batch("DROP TRIGGER fail_second_draft")
        .unwrap();
    let ids = store
        .create_purchase_order_drafts(input(selections.clone()))
        .unwrap();
    assert_eq!(ids.len(), 3);
    let mut reversed = selections.clone();
    reversed.reverse();
    assert_eq!(
        store.create_purchase_order_drafts(input(reversed)).unwrap(),
        ids
    );
    assert!(store.create_purchase_order_drafts(input(stale)).is_err());
    let drafts = json!(store.purchase_order_drafts().unwrap());
    let rows = drafts.as_array().unwrap();
    let main = rows
        .iter()
        .find(|row| row["locationName"] == "Main")
        .unwrap();
    assert_eq!(main["lineCount"], 2);
    assert_eq!(
        rows.iter()
            .filter(|row| row["locationName"] == "Draft Depot")
            .count(),
        2
    );
    assert!(rows.iter().any(
        |row| row["supplierName"] == "Second supplier" && row["locationName"] == "Draft Depot"
    ));
    let id: Uuid = main["id"].as_str().unwrap().parse().unwrap();
    let order = json!(store.purchase_order_draft(id).unwrap());
    assert_eq!(order["lines"][0]["unitPricePaise"], 1000);
    assert!(order["lines"][1]["unitPricePaise"].is_null());
    let edit = || {
        serde_json::from_value(json!({
            "id":id,"revision":order["revision"],"notes":"Confirm unit rate",
            "lines":[{"productId":product,"quantityMilli":2000,"unitPricePaise":1100}]
        }))
        .unwrap()
    };
    let updated = json!(store.update_purchase_order_draft(edit()).unwrap());
    assert_eq!(updated["notes"], "Confirm unit rate");
    assert_eq!(updated["lines"][0]["quantityMilli"], 2000);
    assert_eq!(updated["lines"][0]["unitPricePaise"], 1100);
    assert_eq!(updated["lineCount"], 1);
    assert!(store.update_purchase_order_draft(edit()).is_err());
    assert!(store.discard_purchase_order_draft(id, 1).is_err());
    store.discard_purchase_order_draft(id, 2).unwrap();
    assert!(store.purchase_order_draft(id).is_err());
    assert_eq!(store.purchase_order_drafts().unwrap().len(), 2);
    assert_eq!(before, snapshot(&store));
}

#[test]
fn valuation_reconstructs_historical_balances_and_preserves_receipt_batches_across_transfers() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let supplier_id = supplier(&mut store, true);
    let depot = store.add_stock_location("Depot").unwrap();
    let mut purchase = bill(supplier_id, product);
    purchase.lines[0].unit_price_paise = 3000;
    store.post_purchase(purchase).unwrap();
    let date = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    sale.invoice_date = date(3);
    sale.lines[0].quantity_milli = 1000;
    let invoice = store.post_sale(sale).unwrap();
    store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":null,"toLocationId":depot,
        "date":date(4),"quantityMilli":4000,"reason":"Move to depot"
    })).unwrap()).unwrap();
    store
        .cancel_sales_invoice(cancellation_input(invoice.id, date(5)), false)
        .unwrap();

    let report = |method, from, through, warehouse| {
        json!(store
            .stock_valuation(stock_valuation::ValuationInput {
                from: date(from),
                through: date(through),
                method,
                warehouse,
                product_id: Some(product),
            })
            .unwrap())["rows"]
            .as_array()
            .unwrap()
            .clone()
    };
    use stock_valuation::ValuationMethod::{Fifo, WeightedAverage};
    let sum = |rows: &[Value], side: &str| {
        rows.iter()
            .map(|row| row[side]["valuePaise"].as_i64().unwrap())
            .sum::<i64>()
    };
    let before_receipt = report(Fifo, 1, 1, None);
    assert_eq!(sum(&before_receipt, "opening"), 0);
    assert_eq!(sum(&before_receipt, "closing"), 4800);
    let fifo = report(Fifo, 2, 4, None);
    let average = report(WeightedAverage, 2, 4, None);
    assert_eq!(sum(&fifo, "opening"), 4800);
    assert_eq!(sum(&average, "opening"), 4800);
    assert_eq!(sum(&fifo, "closing"), 9600);
    assert_eq!(sum(&average, "closing"), 9000);
    let fifo_depot = report(Fifo, 2, 4, Some(depot.to_string()));
    assert_eq!(sum(&fifo_depot, "closing"), 6600);
    let average_depot = report(WeightedAverage, 2, 4, Some(depot.to_string()));
    assert_eq!(sum(&average_depot, "closing"), 7200);
    assert_eq!(average_depot[0]["batchNumber"], 1);
    assert_eq!(average_depot[0]["receivedOn"], "2017-07-01");
    assert_eq!(
        average_depot[0]["closing"],
        json!({"quantityMilli":3000,"valuePaise":5400})
    );
    assert_eq!(average_depot[1]["batchNumber"], 2);
    assert_eq!(
        average_depot[1]["closing"],
        json!({"quantityMilli":1000,"valuePaise":1800})
    );
    let after_return = report(WeightedAverage, 5, 5, Some(String::new()));
    assert_eq!(sum(&after_return, "opening"), 1800);
    assert_eq!(sum(&after_return, "closing"), 3600);
    let returned = after_return
        .iter()
        .find(|row| row["batchNumber"] == 1)
        .unwrap();
    assert_eq!(returned["closing"]["quantityMilli"], 1000);
    assert_eq!(sum(&report(Fifo, 5, 5, None), "closing"), 10800);
    assert_eq!(sum(&report(WeightedAverage, 5, 5, None), "closing"), 10800);
    assert!(store
        .stock_valuation(stock_valuation::ValuationInput {
            from: date(5),
            through: date(4),
            method: Fifo,
            warehouse: None,
            product_id: None,
        })
        .is_err());
}

#[test]
fn reconciliation_reads_the_posted_purchase_tax_and_supplier_identity() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let mut input = bill(supplier_id, sale.lines[0].product_id);
    input.reverse_charge = true;
    let date = input.bill_date;
    store.post_purchase(input).unwrap();
    let rows = json!(store
        .reconciliation_purchases(&owner.company_id, date, date)
        .unwrap());
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["gstin"], "27AAPFU0939F2ZU");
    assert_eq!(rows[0]["taxablePaise"], 2000);
    assert_eq!(rows[0]["cgstPaise"], 180);
    assert_eq!(rows[0]["sgstPaise"], 180);
    assert_eq!(rows[0]["reverseCharge"], true);
    assert!(store
        .reconciliation_purchases("different-company", date, date)
        .is_err());
    assert!(store
        .reconciliation_purchases(
            &owner.company_id,
            date.succ_opt().unwrap(),
            date.succ_opt().unwrap()
        )
        .unwrap()
        .is_empty());
}

fn purchase_copy(input: &PurchaseInput) -> PurchaseInput {
    serde_json::from_value(json!(input)).unwrap()
}

#[test]
fn transfers_preserve_fifo_cost_and_sales_and_returns_use_the_selected_location() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let depot = store.add_stock_location("Depot").unwrap();
    assert!(store.add_stock_location("depot").is_err());
    assert!(store.add_stock_location("Main").is_err());
    let supplier_id = supplier(&mut store, true);
    store.post_purchase(bill(supplier_id, product)).unwrap();

    let request_id = Uuid::new_v4();
    let input = |id, quantity, date| {
        serde_json::from_value::<locations::TransferInput>(json!({
            "requestId":id, "productId":product, "fromLocationId":null, "toLocationId":depot,
            "date":date, "quantityMilli":quantity, "reason":"Replenish depot"
        }))
        .unwrap()
    };
    let transfer = store
        .post_stock_transfer(input(request_id, 5_000, "2017-07-03"))
        .unwrap();
    assert_eq!(json!(transfer)["valuePaise"], 5_800);
    store
        .post_stock_transfer(input(request_id, 5_000, "2017-07-03"))
        .unwrap();
    assert!(store
        .post_stock_transfer(input(Uuid::new_v4(), 1_500, "2017-07-03"))
        .is_err());
    assert_eq!(balance(&store), (6_000, 6_800));
    assert_eq!(posted_amount(&store, request_id, "inventory"), (0, 0));
    let balances = |store: &Store| json!(store.stock_levels(product).unwrap());
    assert_eq!(
        balances(&store),
        json!([
            {"locationId":null,"quantityMilli":1000,"onHandMilli":1000,"reservedMilli":0,"availableMilli":1000,"valuePaise":1000},
            {"locationId":depot,"quantityMilli":5000,"onHandMilli":5000,"reservedMilli":0,"availableMilli":5000,"valuePaise":5800}
        ])
    );
    let ledger = json!(store.stock_ledger(product, 0).unwrap());
    let movements: Vec<_> = ledger
        .as_array()
        .unwrap()
        .iter()
        .filter(|movement| movement["kind"] == "stock_transfer")
        .collect();
    assert_eq!(movements.len(), 2);
    assert!(movements.iter().any(|entry| entry["locationName"] == "Main"
        && entry["quantityMilli"] == -5000
        && entry["balanceMilli"] == 1000));
    assert!(movements
        .iter()
        .any(|entry| entry["locationName"] == "Depot"
            && entry["quantityMilli"] == 5000
            && entry["balanceMilli"] == 5000));

    let day = NaiveDate::from_ymd_opt(2017, 7, 3).unwrap();
    sale.invoice_date = day;
    sale.lines[0].quantity_milli = 2_000;
    assert!(store.post_sale(copy(&sale)).is_err());
    sale.location_id = Some(depot);
    let invoice = store.post_sale(sale).unwrap();
    assert_eq!(
        store.sales_invoice(invoice.id).unwrap()["locationId"],
        json!(depot)
    );
    assert_eq!(balance(&store), (4_000, 4_400));
    let series = store.create_credit_note_series(day, "CN").unwrap();
    let credit = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            day,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 2_000,
            },
            gst_credit(),
        ))
        .unwrap();
    assert_eq!(credit.stock_restored_paise, 2_400);
    assert_eq!(balances(&store)[0]["quantityMilli"], 1_000);
    assert_eq!(balances(&store)[1]["quantityMilli"], 5_000);
    assert_eq!(balance(&store), (6_000, 6_800));

    let mut depot_purchase = bill(supplier_id, product);
    depot_purchase.supplier_reference = "INV/002".into();
    depot_purchase.location_id = Some(depot);
    assert!(store.post_purchase(purchase_copy(&depot_purchase)).is_err());
    depot_purchase.bill_date = day.succ_opt().unwrap();
    store.post_purchase(depot_purchase).unwrap();
    assert_eq!(balances(&store)[0]["quantityMilli"], 1_000);
    assert_eq!(balances(&store)[1]["quantityMilli"], 7_000);
}

fn posted_amount(store: &Store, source_id: Uuid, code: &str) -> (i64, i64) {
    store
        .db
        .query_row(
            "SELECT coalesce(sum(debit_paise),0), coalesce(sum(credit_paise),0)
         FROM journal_lines WHERE source_id=?1 AND account_code=?2",
            params![source_id.to_string(), code],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

#[test]
fn purchase_lots_are_consumed_in_fifo_order_with_blocked_tax_in_cost() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let supplier = supplier(&mut store, true);
    let first_bill = bill(supplier, sale.lines[0].product_id);
    let first = store.post_purchase(purchase_copy(&first_bill)).unwrap();
    assert_eq!(first.payable_paise, 2_360);
    assert_eq!(
        posted_amount(&store, first.id, "input_cgst_pending"),
        (180, 0)
    );
    assert_eq!(
        posted_amount(&store, first.id, "trade_payables"),
        (0, 2_360)
    );
    assert_eq!(
        store.post_purchase(purchase_copy(&first_bill)).unwrap().id,
        first.id
    );
    let mut duplicate = purchase_copy(&first_bill);
    duplicate.request_id = Uuid::new_v4();
    duplicate.supplier_reference = " inv/001 ".into();
    assert!(store
        .post_purchase(duplicate)
        .unwrap_err()
        .to_string()
        .contains("already posted"));

    let mut second_bill = bill(supplier, sale.lines[0].product_id);
    second_bill.supplier_reference = "INV/002".into();
    second_bill.bill_date = NaiveDate::from_ymd_opt(2017, 7, 3).unwrap();
    second_bill.lines[0].quantity_milli = 3_000;
    second_bill.lines[0].unit_price_paise = 2_000;
    second_bill.lines[0].itc_status = ItcStatus::Blocked;
    let second = store.post_purchase(second_bill).unwrap();
    let second_snapshot = store.purchase_bill(second.id).unwrap();
    assert_eq!(second_snapshot["lines"][0]["itcStatus"], "blocked");
    assert_eq!(second_snapshot["lines"][0]["inventoryValuePaise"], 7_080);
    assert_eq!(
        posted_amount(&store, second.id, "input_cgst_pending"),
        (0, 0)
    );

    sale.invoice_date = NaiveDate::from_ymd_opt(2017, 7, 4).unwrap();
    sale.lines[0].quantity_milli = 7_000;
    let posted = store.post_sale(sale).unwrap();
    assert_eq!(
        posted_amount(&store, posted.id, "cost_of_goods_sold"),
        (9_160, 0)
    );
    assert_eq!(posted_amount(&store, posted.id, "inventory"), (0, 9_160));
    assert_eq!(balance(&store), (2_000, 4_720));
    let mut lots = store
        .db
        .prepare(
            "SELECT remaining_milli, remaining_value_paise
        FROM stock_lots ORDER BY received_on, receipt_sequence",
        )
        .unwrap();
    let lots = lots
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(lots, [(0, 0), (0, 0), (2_000, 4_720)]);
    let withdrawals: i64 = store
        .db
        .query_row(
            "SELECT count(DISTINCT lot_id) FROM stock_movements
        WHERE source_id=?",
            [posted.id.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(withdrawals, 3);
}

#[test]
fn reverse_charge_is_a_separate_liability_and_eligible_credit_is_pending() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier = supplier(&mut store, false);
    let mut input = bill(supplier, sale.lines[0].product_id);
    input.reverse_charge = true;
    let posted = store.post_purchase(input).unwrap();
    assert_eq!(
        (posted.payable_paise, posted.reverse_charge_paise),
        (2_000, 360)
    );
    assert_eq!(
        posted_amount(&store, posted.id, "trade_payables"),
        (0, 2_000)
    );
    assert_eq!(
        posted_amount(&store, posted.id, "rcm_cgst_payable"),
        (0, 180)
    );
    assert_eq!(
        posted_amount(&store, posted.id, "rcm_cgst_pending_payment"),
        (180, 0)
    );
    assert_eq!(
        posted_amount(&store, posted.id, "input_cgst_pending"),
        (0, 0)
    );
}

#[test]
fn reverse_charge_settles_separately_from_deposit_and_preserves_partial_bill_balances() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let mut first = bill(supplier_id, sale.lines[0].product_id);
    first.reverse_charge = true;
    first.lines[0].quantity_milli = 1_000;
    let mut blocked: PurchaseLineInput = serde_json::from_value(json!(first.lines[0])).unwrap();
    blocked.itc_status = ItcStatus::Blocked;
    first.lines.push(blocked);
    let mut second = bill(supplier_id, sale.lines[0].product_id);
    second.reverse_charge = true;
    second.supplier_reference = "INV/002".into();
    let first = store.post_purchase(first).unwrap();
    let second = store.post_purchase(second).unwrap();
    let date = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let components =
        |cgst, sgst| json!({"cgstPaise":cgst,"sgstPaise":sgst,"utgstPaise":0,"igstPaise":0});
    let mut deposit = json!({"requestId":Uuid::new_v4(),"date":date(3),"mode":"bank","reference":"CIN-001","tax":components(360,360)});
    let first_offset = json!({"requestId":Uuid::new_v4(),"date":date(4),"reference":"OFFSET-001",
        "allocations":[{"billId":first.id,"tax":components(90,90)}]});
    assert!(
        matches!(store.post_rcm_settlement(serde_json::from_value(first_offset.clone()).unwrap()),
        Err(Error::Invalid(message)) if message.contains("insufficient"))
    );
    store
        .record_gst_cash_deposit(serde_json::from_value(deposit.clone()).unwrap())
        .unwrap();
    store
        .record_gst_cash_deposit(serde_json::from_value(deposit.clone()).unwrap())
        .unwrap();
    deposit["requestId"] = json!(Uuid::new_v4());
    assert!(store
        .record_gst_cash_deposit(serde_json::from_value(deposit).unwrap())
        .is_err());
    store
        .post_rcm_settlement(serde_json::from_value(first_offset.clone()).unwrap())
        .unwrap();
    store
        .post_rcm_settlement(serde_json::from_value(first_offset).unwrap())
        .unwrap();
    let report = |store: &Store, day| json!(store.reverse_charge_status(date(day)).unwrap());
    assert_eq!(report(&store, 3)["cash"]["cgstPaise"], 360);
    let partial = report(&store, 4);
    let available_itc = json!(store.purchase_itc_register(date(4)).unwrap());
    let credit = available_itc
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(first.id))
        .unwrap();
    assert_eq!(credit["pendingReview"]["cgstPaise"], 45);
    assert_eq!(credit["awaitingRcmPayment"]["cgstPaise"], 45);
    assert_eq!(credit["blockedOrIneligible"]["cgstPaise"], 90);
    assert_eq!(partial["cash"]["cgstPaise"], 270);
    let first_bill = partial["bills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(first.id))
        .unwrap();
    assert_eq!(first_bill["paid"]["cgstPaise"], 90);
    assert_eq!(first_bill["outstanding"]["cgstPaise"], 90);
    let tb = json!(store.trial_balance(date(1), date(4)).unwrap());
    let row = tb["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["accountCode"] == "input_cgst_pending")
        .unwrap();
    assert_eq!(row["closing"]["debitPaise"], 45);

    let late = json!({"requestId":Uuid::new_v4(),"date":date(5),"reference":"OFFSET-002",
        "allocations":[{"billId":first.id,"tax":components(90,90)},{"billId":second.id,"tax":components(180,180)}]});
    store
        .post_rcm_settlement(serde_json::from_value(late).unwrap())
        .unwrap();
    let full = report(&store, 5);
    assert_eq!(full["cash"]["cgstPaise"], 0);
    assert!(full["bills"]
        .as_array()
        .unwrap()
        .iter()
        .all(|bill| bill["outstanding"] == components(0, 0)));
    let bank = store
        .money_book_export(MoneyAccount::Bank, date(1), date(5))
        .unwrap();
    assert_eq!(bank.payments_paise, 720);
    assert_eq!(bank.rows.len(), 1);
    assert_eq!(
        bank.rows[0].reference.as_deref(),
        Some("GST cash deposit · CIN-001")
    );
    assert_eq!(store.balance_sheet(date(5)).unwrap().difference_paise, 0);
    assert_eq!(
        store
            .audit_events(100, 0)
            .unwrap()
            .iter()
            .filter(|row| row.entity_type == "rcm_settlement")
            .count(),
        2
    );
}

#[test]
fn purchase_itc_records_partial_review_and_filed_claim_against_the_bill() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let mut purchase = bill(supplier_id, sale.lines[0].product_id);
    purchase.lines[0].quantity_milli = 1_000;
    let mut blocked: PurchaseLineInput = serde_json::from_value(json!(purchase.lines[0])).unwrap();
    blocked.itc_status = ItcStatus::Blocked;
    purchase.lines.push(blocked);
    let bill = store.post_purchase(purchase).unwrap();
    let date = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let heads =
        |amount| json!({"cgstPaise":amount,"sgstPaise":amount,"utgstPaise":0,"igstPaise":0});
    let mut claim = json!({"requestId":Uuid::new_v4(),"billId":bill.id,"date":date(5),"tax":heads(30),
        "reason":"Included in filed return","filing":{"period":date(1),"reference":"RETURN-001"}});
    assert!(
        matches!(store.record_purchase_itc(serde_json::from_value(claim.clone()).unwrap()),
        Err(Error::Invalid(message)) if message.contains("available balance"))
    );
    let review = json!({"requestId":Uuid::new_v4(),"billId":bill.id,"date":date(4),"tax":heads(60),
        "reason":"Verified bill and return support","filing":null});
    store
        .record_purchase_itc(serde_json::from_value(review.clone()).unwrap())
        .unwrap();
    store
        .record_purchase_itc(serde_json::from_value(review).unwrap())
        .unwrap();
    store
        .record_purchase_itc(serde_json::from_value(claim.clone()).unwrap())
        .unwrap();
    store
        .record_purchase_itc(serde_json::from_value(claim.clone()).unwrap())
        .unwrap();
    claim["requestId"] = json!(Uuid::new_v4());
    assert!(
        matches!(store.record_purchase_itc(serde_json::from_value(claim).unwrap()),
        Err(Error::Invalid(message)) if message.contains("filing reference"))
    );
    let before = json!(store.purchase_itc_register(date(4)).unwrap());
    let after = json!(store.purchase_itc_register(date(5)).unwrap());
    assert_eq!(before[0]["eligibleUnclaimed"]["cgstPaise"], 60);
    assert_eq!(before[0]["claimed"]["cgstPaise"], 0);
    assert_eq!(after[0]["pendingReview"]["cgstPaise"], 30);
    assert_eq!(after[0]["eligibleUnclaimed"]["cgstPaise"], 30);
    assert_eq!(after[0]["claimed"]["cgstPaise"], 30);
    assert_eq!(after[0]["blockedOrIneligible"]["cgstPaise"], 90);
    let history = json!(store.purchase_itc_history(bill.id, date(5)).unwrap());
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["filingReference"], "RETURN-001");
    let trial = store.trial_balance(date(1), date(5)).unwrap();
    assert!(trial.balanced);
    let claimed = trial
        .rows
        .iter()
        .find(|row| row.account_code == "input_cgst_claimed")
        .unwrap();
    let pending = trial
        .rows
        .iter()
        .find(|row| row.account_code == "input_cgst_pending")
        .unwrap();
    assert_eq!(claimed.closing.debit_paise, 30);
    assert_eq!(pending.closing.debit_paise, 60);
}

#[test]
fn purchase_failure_rolls_back_stock_and_supplier_payable() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier = supplier(&mut store, true);
    let input = bill(supplier, sale.lines[0].product_id);
    store
        .db
        .execute_batch(
            "CREATE TRIGGER fail_bill_audit BEFORE INSERT ON audit_events
        WHEN NEW.entity_type='purchase_bill' BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
    assert!(store.post_purchase(purchase_copy(&input)).is_err());
    assert_eq!(balance(&store), (4_000, 4_800));
    assert_eq!(
        posted_amount(&store, input.request_id, "trade_payables"),
        (0, 0)
    );
    assert!(store.purchase_bill(input.request_id).is_err());
    let lots: i64 = store
        .db
        .query_row("SELECT count(*) FROM stock_lots", [], |row| row.get(0))
        .unwrap();
    assert_eq!(lots, 1);
    store
        .db
        .execute_batch("DROP TRIGGER fail_bill_audit")
        .unwrap();
    assert_eq!(store.post_purchase(input).unwrap().payable_paise, 2_360);
}

#[test]
fn fifo_migration_preserves_an_existing_partially_consumed_opening_lot() {
    let db = Connection::open_in_memory().unwrap();
    for migration in &MIGRATIONS[..3] {
        db.execute_batch(migration).unwrap();
    }
    db.pragma_update(None, "user_version", 3).unwrap();
    let company = Uuid::new_v4().to_string();
    let product = Uuid::new_v4().to_string();
    let device = Uuid::new_v4().to_string();
    let stamp = now();
    db.execute("INSERT INTO companies (id,legal_name,state_code,address_json,created_at,updated_at,device_id)
        VALUES (?1,'Test','27','{}',?2,?2,?3)", params![company, stamp, device]).unwrap();
    db.execute(
        "INSERT INTO products (id,company_id,name,sale_price_paise,gst_bps,opening_date,
        opening_milli,opening_unit_cost_paise,created_at,updated_at,device_id)
        VALUES (?1,?2,'Item',4000,1800,'2017-07-01',4000,1200,?3,?3,?4)",
        params![product, company, stamp, device],
    )
    .unwrap();
    for (kind, quantity, value) in [
        ("opening_stock", 4000, 4800),
        ("sales_invoice", -2500, -3000),
    ] {
        db.execute(
            "INSERT INTO stock_movements (id,company_id,product_id,source_type,source_id,
            movement_date,quantity_milli,value_paise,created_at,updated_at,device_id)
            VALUES (?1,?2,?3,?4,?5,'2017-07-01',?6,?7,?8,?8,?9)",
            params![
                Uuid::new_v4().to_string(),
                company,
                product,
                kind,
                Uuid::new_v4().to_string(),
                quantity,
                value,
                stamp,
                device
            ],
        )
        .unwrap();
    }
    let store = Store::from_connection(db).unwrap();
    assert_eq!(balance(&store), (1_500, 1_800));
    let lot = store
        .db
        .query_row(
            "SELECT remaining_milli,remaining_value_paise FROM stock_lots",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap();
    assert_eq!(lot, (1_500, 1_800));
}

fn payment(
    direction: PaymentDirection,
    party_id: Uuid,
    document_id: Uuid,
    day: u32,
    mode: PaymentMode,
    amount_paise: i64,
) -> PaymentInput {
    PaymentInput {
        request_id: Uuid::new_v4(),
        direction,
        party_id,
        mode,
        reference: None,
        payment_date: NaiveDate::from_ymd_opt(2017, 7, day).unwrap(),
        allocations: vec![AllocationInput {
            document_id,
            amount_paise,
        }],
    }
}

fn payment_copy(input: &PaymentInput) -> PaymentInput {
    serde_json::from_value(json!(input)).unwrap()
}

#[test]
fn year_end_closes_temporary_accounts_once_and_preserves_books_and_tax_reports() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, mut sale) = dated_fixture(&mut store, "2025-04-01", "2026-03-01");
    let march = sale.invoice_date;
    let year_end = "2026-03-31".parse().unwrap();
    let april = "2026-04-01".parse().unwrap();
    let year_id = store
        .db
        .query_row(
            "SELECT id FROM financial_years WHERE company_id=?1",
            [&owner.company_id],
            |row| row.get::<_, String>(0),
        )
        .unwrap()
        .parse()
        .unwrap();
    let product = sale.lines[0].product_id;
    let customer = sale.customer_id;
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    let supplier_id = supplier(&mut store, true);
    let mut purchase = bill(supplier_id, product);
    purchase.bill_date = march;
    let payable = store.post_purchase(purchase).unwrap();
    sale.lines[0].quantity_milli = 1_000;
    let invoice = store.post_sale(copy(&sale)).unwrap();
    let stale = json!(store.review_year_end(year_id).unwrap());
    sale.request_id = Uuid::new_v4();
    store.post_sale(copy(&sale)).unwrap();
    assert!(
        matches!(store.close_financial_year(year_id, stale["token"].as_str().unwrap(), "Review completed"),
        Err(Error::Invalid(message)) if message.contains("changed"))
    );

    for (mode, paise) in [(PaymentMode::Cash, 500), (PaymentMode::Bank, 600)] {
        let mut receipt = payment(
            PaymentDirection::CustomerReceipt,
            customer,
            invoice.id,
            2,
            mode,
            paise,
        );
        receipt.payment_date = march;
        store.post_payment(receipt).unwrap();
    }
    let review = json!(store.review_year_end(year_id).unwrap());
    assert_eq!(review["profitOrLossPaise"], 5_600);
    let token = review["token"].as_str().unwrap();
    let stock_before = balance(&store);
    assert_eq!(
        store
            .profit_and_loss(march, year_end)
            .unwrap()
            .net_profit_paise,
        5_600
    );
    let gst_before = preflight(&store, march, Some(0));
    store
        .close_financial_year(year_id, token, "Review completed")
        .unwrap();
    store
        .close_financial_year(year_id, token, "Review completed")
        .unwrap();
    assert_eq!(store.list_financial_years().unwrap().len(), 2);
    let audit = store.audit_events(100, 0).unwrap();
    assert_eq!(
        audit
            .iter()
            .filter(|row| row.entity_type == "year_end_close")
            .count(),
        1
    );
    assert!(audit
        .iter()
        .any(|row| row.action == "lock" && row.reason.as_deref() == Some("Review completed")));
    assert_eq!(
        json!(store.review_year_end(year_id).unwrap())["reason"],
        "Review completed"
    );
    assert_eq!(balance(&store), stock_before);
    assert_eq!(
        store
            .profit_and_loss(march, year_end)
            .unwrap()
            .net_profit_paise,
        5_600
    );
    assert_eq!(
        preflight(&store, march, Some(0))["previewJson"],
        gst_before["previewJson"]
    );
    assert_eq!(store.balance_sheet(year_end).unwrap().difference_paise, 0);
    let trial = store.trial_balance(april, april).unwrap();
    assert!(trial.balanced);
    let opening = |code: &str| {
        let row = trial
            .rows
            .iter()
            .find(|row| row.account_code == code)
            .unwrap();
        (row.opening.debit_paise, row.opening.credit_paise)
    };
    assert_eq!(opening("sales"), (0, 0));
    assert_eq!(opening("retained_earnings"), (0, 5_600));
    assert_eq!(opening("inventory"), (4_400, 0));
    assert_eq!(opening("trade_receivables"), (8_340, 0));
    assert_eq!(opening("trade_payables"), (0, 2_360));
    assert_eq!(opening("cash"), (500, 0));
    assert_eq!(opening("bank"), (600, 0));
    sale.request_id = Uuid::new_v4();
    assert!(
        matches!(store.post_sale(copy(&sale)), Err(Error::Invalid(message)) if message.contains("open financial year"))
    );
    let mut settlement = payment(
        PaymentDirection::SupplierPayment,
        supplier_id,
        payable.id,
        2,
        PaymentMode::Bank,
        2_360,
    );
    settlement.payment_date = april;
    store.post_payment(settlement).unwrap();
    sale.series_id = store.create_invoice_series(april, "NEW").unwrap();
    sale.invoice_date = april;
    store.post_sale(sale).unwrap();
    assert_eq!(
        store
            .profit_and_loss(april, april)
            .unwrap()
            .net_profit_paise,
        2_800
    );
}

#[test]
fn customer_advance_reduces_invoice_without_a_second_cash_receipt() {
    use super::advances::{ApplyAdvance, ReceiveAdvance};
    use crate::storage::reports::PartyKind;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let date = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let advance = Uuid::new_v4();
    let receipt = || ReceiveAdvance {
        request_id: advance,
        customer_id: customer,
        date: date(1),
        mode: PaymentMode::Bank,
        amount_paise: 8000,
        reference: Some("Receipt 1".into()),
    };
    store.receive_customer_advance(receipt()).unwrap();
    store.receive_customer_advance(receipt()).unwrap();
    sale.invoice_date = date(2);
    sale.lines[0].quantity_milli = 1000;
    let invoice = store.post_sale(sale).unwrap();
    let request_id = Uuid::new_v4();
    let application = |id, day, amount| ApplyAdvance {
        request_id: id,
        advance_id: advance,
        invoice_id: invoice.id,
        date: date(day),
        amount_paise: amount,
    };
    assert!(store
        .apply_customer_advance(application(request_id, 1, 2000))
        .is_err());
    store
        .apply_customer_advance(application(request_id, 3, 2000))
        .unwrap();
    store
        .apply_customer_advance(application(request_id, 3, 2000))
        .unwrap();
    assert!(store
        .apply_customer_advance(application(Uuid::new_v4(), 3, 2721))
        .is_err());
    assert!(store
        .post_payment(payment(
            PaymentDirection::CustomerReceipt,
            customer,
            invoice.id,
            3,
            PaymentMode::Cash,
            2721
        ))
        .is_err());
    let outstanding = |store: &Store, day| {
        store
            .outstanding_documents(
                PaymentDirection::CustomerReceipt,
                date(day),
                Some(customer),
                10,
                0,
            )
            .unwrap()
    };
    assert_eq!(outstanding(&store, 2)[0].outstanding_paise, 4720);
    assert_eq!(outstanding(&store, 3)[0].outstanding_paise, 2720);
    assert!(store
        .cancel_sales_invoice(cancellation_input(invoice.id, date(3)), true)
        .is_err());
    let bank = store
        .money_book(MoneyAccount::Bank, date(1), date(3), 10, 0)
        .unwrap();
    assert_eq!(bank.rows.len(), 1);
    assert_eq!(bank.receipts_paise, 8000);
    let statement = json!(store
        .party_statement(customer, PartyKind::Customer, date(1), date(3))
        .unwrap());
    assert_eq!(statement["advanceAvailablePaise"], 6000);
    assert_eq!(statement["rows"][2]["kind"], "customer_advance_application");
    assert_eq!(statement["rows"][2]["creditPaise"], 2000);
    assert_eq!(statement["closingPaise"], -3280);
    let series = store.create_credit_note_series(date(4), "CN").unwrap();
    let credit = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            date(4),
            CreditAdjustment::PriceCorrection { net_paise: 3000 },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    assert_eq!(credit.refund_payable_paise, 280);
    assert!(outstanding(&store, 4).is_empty());
}

#[test]
fn customer_refunds_settle_credit_notes_and_appear_in_both_money_books() {
    use super::refunds::RefundInput;
    use crate::storage::reports::PartyKind;

    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let date = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let invoice = store.post_sale(sale).unwrap();
    store
        .post_payment(payment(
            PaymentDirection::CustomerReceipt,
            customer,
            invoice.id,
            2,
            PaymentMode::Cash,
            invoice.total_paise,
        ))
        .unwrap();
    let series = store.create_credit_note_series(date(3), "CN").unwrap();
    let note = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            date(3),
            CreditAdjustment::PriceCorrection { net_paise: 1500 },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    let first = Uuid::new_v4();
    let refund = |request_id, day, mode, amount_paise| RefundInput {
        request_id,
        credit_note_id: note.id,
        date: date(day),
        mode,
        amount_paise,
        reference: Some("Confirmation 42".into()),
        reason: "Customer credit settled".into(),
    };
    assert!(store
        .post_customer_refund(refund(first, 2, PaymentMode::Cash, 600))
        .is_err());
    store
        .post_customer_refund(refund(first, 4, PaymentMode::Cash, 600))
        .unwrap();
    store
        .post_customer_refund(refund(first, 4, PaymentMode::Cash, 600))
        .unwrap();
    assert!(store
        .post_customer_refund(refund(first, 4, PaymentMode::Bank, 600))
        .is_err());
    assert!(store
        .post_customer_refund(refund(Uuid::new_v4(), 5, PaymentMode::Bank, 901))
        .is_err());
    assert_eq!(
        store.sales_credit_note(note.id).unwrap()["refundRemainingPaise"],
        900
    );
    store
        .post_customer_refund(refund(Uuid::new_v4(), 5, PaymentMode::Bank, 900))
        .unwrap();
    assert_eq!(
        store.sales_credit_note(note.id).unwrap()["refundRemainingPaise"],
        0
    );
    let statement = json!(store
        .party_statement(customer, PartyKind::Customer, date(3), date(5))
        .unwrap());
    assert_eq!(statement["rows"][0]["balancePaise"], -1500);
    assert_eq!(statement["rows"][1]["kind"], "customer_refund");
    assert_eq!(statement["rows"][1]["balancePaise"], -900);
    assert_eq!(statement["closingPaise"], 0);
    for (account, amount) in [(MoneyAccount::Cash, 600), (MoneyAccount::Bank, 900)] {
        let book = store.money_book(account, date(3), date(5), 10, 0).unwrap();
        assert_eq!(book.payments_paise, amount);
        assert_eq!(
            book.rows[0].reference.as_deref(),
            Some("Refund CN/000001 · Confirmation 42")
        );
    }
    let audit = store.audit_events(30, 0).unwrap();
    assert_eq!(
        audit
            .iter()
            .filter(|event| event.entity_type == "customer_refund")
            .count(),
        2
    );
}

#[test]
fn party_statements_reconcile_opening_payments_credits_and_outstanding() {
    use crate::storage::reports::PartyKind;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let product = sale.lines[0].product_id;
    let invoice = store.post_sale(sale).unwrap();
    let supplier_id = supplier(&mut store, true);
    let purchase = store.post_purchase(bill(supplier_id, product)).unwrap();
    let mut receipt = payment(
        PaymentDirection::CustomerReceipt,
        customer,
        invoice.id,
        2,
        PaymentMode::Cash,
        4_000,
    );
    receipt.reference = Some("REC/001".into());
    store.post_payment(receipt).unwrap();
    let through = NaiveDate::from_ymd_opt(2017, 7, 3).unwrap();
    let credit_series = store.create_credit_note_series(through, "CN").unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            credit_series,
            through,
            CreditAdjustment::PriceCorrection { net_paise: 500 },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    store
        .post_payment(payment(
            PaymentDirection::SupplierPayment,
            supplier_id,
            purchase.id,
            3,
            PaymentMode::Bank,
            1_000,
        ))
        .unwrap();
    let from = through.pred_opt().unwrap();
    let auditor = store.grant_auditor("Auditor", "678901").unwrap();
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            auditor.user_id.parse().unwrap(),
            "678901",
        )
        .unwrap();
    let report = json!(store
        .party_statement(customer, PartyKind::Customer, from, through)
        .unwrap());
    assert_eq!(report["openingPaise"], 11_800);
    assert_eq!(report["rows"][0]["reference"], "REC/001");
    assert_eq!(report["rows"][0]["balancePaise"], 7_800);
    assert_eq!(report["rows"][1]["reference"], "CN/000001");
    assert_eq!(report["closingPaise"], 7_300);
    let outstanding = store
        .outstanding_documents(
            PaymentDirection::CustomerReceipt,
            through,
            Some(customer),
            20,
            0,
        )
        .unwrap();
    assert_eq!(outstanding[0].outstanding_paise, 7_300);
    assert_eq!(outstanding[0].credited_paise, 500);
    let report = json!(store
        .party_statement(supplier_id, PartyKind::Supplier, from, through)
        .unwrap());
    assert_eq!(report["openingPaise"], 0);
    assert_eq!(report["rows"][0]["reference"], "INV/001");
    assert_eq!(report["rows"][0]["balancePaise"], 2_360);
    assert_eq!(report["closingPaise"], 1_360);
    assert!(store
        .party_statement(Uuid::new_v4(), PartyKind::Customer, from, through)
        .is_err());
    assert!(store
        .party_statement(customer, PartyKind::Customer, through, from)
        .is_err());
}

#[test]
fn customer_receipts_update_historical_balances_and_close_the_invoice() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let posted = store.post_sale(sale).unwrap();
    let direction = PaymentDirection::CustomerReceipt;
    let partial = payment(direction, customer, posted.id, 2, PaymentMode::Cash, 4_000);
    let partial_date = partial.payment_date;
    let receipt = store.post_payment(payment_copy(&partial)).unwrap();
    assert_eq!(receipt.total_paise, 4_000);
    assert_eq!(posted_amount(&store, receipt.id, "cash"), (4_000, 0));
    assert_eq!(
        posted_amount(&store, receipt.id, "trade_receivables"),
        (0, 4_000)
    );
    assert_eq!(store.post_payment(partial).unwrap().id, receipt.id);
    let original = store
        .outstanding_documents(direction, posted.invoice_date, None, 50, 0)
        .unwrap();
    assert_eq!(original[0].outstanding_paise, 11_800);
    let remaining = store
        .outstanding_documents(direction, partial_date, Some(customer), 50, 0)
        .unwrap();
    assert_eq!(remaining[0].document_reference, posted.invoice_number);
    assert_eq!(
        (remaining[0].paid_paise, remaining[0].outstanding_paise),
        (4_000, 7_800)
    );

    let mut settlement = payment(direction, customer, posted.id, 3, PaymentMode::Bank, 7_800);
    settlement.reference = Some(" Bank ref ".into());
    let paid = store.post_payment(settlement).unwrap();
    assert_eq!(posted_amount(&store, paid.id, "bank"), (7_800, 0));
    assert_eq!(store.payment(paid.id).unwrap()["reference"], "Bank ref");
    assert!(store
        .outstanding_documents(direction, paid.payment_date, None, 50, 0)
        .unwrap()
        .is_empty());
    assert_eq!(
        store
            .outstanding_documents(direction, partial_date, None, 50, 0)
            .unwrap()[0]
            .outstanding_paise,
        7_800
    );
}

#[test]
fn supplier_payments_allocate_across_bills_and_roll_back_on_late_failure() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let first = store
        .post_purchase(bill(supplier_id, sale.lines[0].product_id))
        .unwrap();
    let mut second_input = bill(supplier_id, sale.lines[0].product_id);
    second_input.supplier_reference = "INV/002".into();
    let second = store.post_purchase(second_input).unwrap();
    let direction = PaymentDirection::SupplierPayment;
    let mut payout = payment(
        direction,
        supplier_id,
        first.id,
        3,
        PaymentMode::Bank,
        2_360,
    );
    payout.allocations.push(AllocationInput {
        document_id: second.id,
        amount_paise: 2_361,
    });
    assert!(store
        .post_payment(payment_copy(&payout))
        .unwrap_err()
        .to_string()
        .contains("exceeds"));
    payout.allocations[1].amount_paise = 360;
    store
        .db
        .execute_batch(
            "CREATE TRIGGER fail_payment_audit BEFORE INSERT ON audit_events
        WHEN NEW.entity_type='payment' BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
    assert!(store.post_payment(payment_copy(&payout)).is_err());
    assert!(store.payment(payout.request_id).is_err());
    assert_eq!(
        posted_amount(&store, payout.request_id, "trade_payables"),
        (0, 0)
    );
    let before = store
        .outstanding_documents(direction, payout.payment_date, None, 50, 0)
        .unwrap();
    assert_eq!(before.len(), 2);
    let totals = store
        .outstanding_parties(direction, payout.payment_date, 50, 0)
        .unwrap();
    assert_eq!(totals[0].party_id, supplier_id.to_string());
    assert_eq!(
        (totals[0].open_documents, totals[0].outstanding_paise),
        (2, 4_720)
    );
    assert!(before
        .iter()
        .all(|document| document.outstanding_paise == 2_360));

    store
        .db
        .execute_batch("DROP TRIGGER fail_payment_audit")
        .unwrap();
    let paid = store.post_payment(payout).unwrap();
    assert_eq!(posted_amount(&store, paid.id, "trade_payables"), (2_720, 0));
    assert_eq!(posted_amount(&store, paid.id, "bank"), (0, 2_720));
    assert!(store
        .audit_events(50, 0)
        .unwrap()
        .iter()
        .any(|event| event.entity_type == "payment" && event.entity_id == paid.id.to_string()));

    let auditor = store.grant_auditor("Auditor", "678901").unwrap();
    store
        .sign_in(
            Uuid::parse_str(&owner.company_id).unwrap(),
            Uuid::parse_str(&auditor.user_id).unwrap(),
            "678901",
        )
        .unwrap();
    let remaining = store
        .outstanding_documents(direction, paid.payment_date, Some(supplier_id), 50, 0)
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].document_id, second.id.to_string());
    assert_eq!(remaining[0].outstanding_paise, 2_000);
    let totals = store
        .outstanding_parties(direction, paid.payment_date, 50, 0)
        .unwrap();
    assert_eq!(
        (totals[0].open_documents, totals[0].outstanding_paise),
        (1, 2_000)
    );
    let blocked = payment(
        direction,
        supplier_id,
        second.id,
        3,
        PaymentMode::Cash,
        2_000,
    );
    assert!(matches!(
        store.post_payment(blocked),
        Err(Error::OwnerRequired)
    ));
}

#[test]
fn payment_cannot_predate_the_document_or_modify_a_locked_period() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    sale.invoice_date = NaiveDate::from_ymd_opt(2017, 7, 2).unwrap();
    let customer = sale.customer_id;
    let posted = store.post_sale(sale).unwrap();
    let direction = PaymentDirection::CustomerReceipt;
    let early = payment(direction, customer, posted.id, 1, PaymentMode::Bank, 1);
    let month = early.payment_date;
    assert!(store
        .post_payment(early)
        .unwrap_err()
        .to_string()
        .contains("earlier"));
    let period = store.create_filing_period(month).unwrap();
    store
        .db
        .execute(
            "UPDATE filing_periods SET gstr1_exported_at=?1 WHERE id=?2",
            params![now(), period.id],
        )
        .unwrap();
    store.mark_period_filed(month).unwrap();
    let locked = payment(direction, customer, posted.id, 2, PaymentMode::Bank, 1);
    assert!(store
        .post_payment(locked)
        .unwrap_err()
        .to_string()
        .contains("locked"));
    assert_eq!(
        store
            .outstanding_documents(direction, posted.invoice_date, None, 50, 0)
            .unwrap()[0]
            .outstanding_paise,
        posted.total_paise
    );
}

#[test]
fn payment_migration_preserves_existing_supplier_journal_entries() {
    let db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    for migration in &MIGRATIONS[..4] {
        db.execute_batch(migration).unwrap();
    }
    db.pragma_update(None, "user_version", 4).unwrap();
    let company = Uuid::new_v4().to_string();
    let supplier = Uuid::new_v4().to_string();
    let device = Uuid::new_v4().to_string();
    let line = Uuid::new_v4().to_string();
    let stamp = now();
    db.execute("INSERT INTO companies (id,legal_name,state_code,address_json,created_at,updated_at,device_id)
        VALUES (?1,'Test','27','{}',?2,?2,?3)", params![company, stamp, device]).unwrap();
    db.execute("INSERT INTO suppliers (id,company_id,name,state_code,billing_address,created_at,updated_at,device_id)
        VALUES (?1,?2,'Supplier','27','Address',?3,?3,?4)", params![supplier, company, stamp, device]).unwrap();
    db.execute("INSERT INTO journal_lines (id,company_id,source_type,source_id,posting_date,account_code,supplier_id,
        debit_paise,credit_paise,created_at,updated_at,device_id)
        VALUES (?1,?2,'purchase_bill',?3,'2017-07-01','trade_payables',?4,0,2360,?5,?5,?6)",
        params![line, company, Uuid::new_v4().to_string(), supplier, stamp, device]).unwrap();
    let store = Store::from_connection(db).unwrap();
    let carried: (String, i64) = store
        .db
        .query_row(
            "SELECT supplier_id,credit_paise FROM journal_lines WHERE id=?",
            [line],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(carried, (supplier, 2_360));
}

#[test]
fn posted_transactions_reconcile_in_historical_accounting_reports() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, mut sale) = fixture(&mut store);
    let day = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let customer_id = sale.customer_id;
    let supplier_id = supplier(&mut store, true);
    let purchase = store
        .post_purchase(bill(supplier_id, sale.lines[0].product_id))
        .unwrap();

    sale.invoice_date = day(3);
    sale.lines[0].quantity_milli = 4_500;
    let sale = store.post_sale(sale).unwrap();
    let incoming = PaymentDirection::CustomerReceipt;
    store
        .post_payment(payment(
            incoming,
            customer_id,
            sale.id,
            4,
            PaymentMode::Cash,
            4_000,
        ))
        .unwrap();
    store
        .post_payment(payment(
            incoming,
            customer_id,
            sale.id,
            5,
            PaymentMode::Bank,
            5_000,
        ))
        .unwrap();
    let mut outgoing = payment(
        PaymentDirection::SupplierPayment,
        supplier_id,
        purchase.id,
        6,
        PaymentMode::Bank,
        purchase.payable_paise,
    );
    outgoing.reference = Some("Supplier transfer".into());
    let outgoing = store.post_payment(outgoing).unwrap();

    let period = store.create_filing_period(day(1)).unwrap();
    store
        .db
        .execute(
            "UPDATE filing_periods SET gstr1_exported_at=?1 WHERE id=?2",
            params![now(), period.id],
        )
        .unwrap();
    store.mark_period_filed(day(1)).unwrap();
    let auditor = store.grant_auditor("Auditor", "678901").unwrap();
    store
        .sign_in(
            Uuid::parse_str(&owner.company_id).unwrap(),
            Uuid::parse_str(&auditor.user_id).unwrap(),
            "678901",
        )
        .unwrap();
    let trial = store.trial_balance(day(2), day(6)).unwrap();
    assert!(trial.balanced);
    assert_eq!(
        (trial.opening.debit_paise, trial.opening.credit_paise),
        (4_800, 4_800)
    );
    assert_eq!(
        (trial.movement.debit_paise, trial.movement.credit_paise),
        (40_260, 40_260)
    );
    assert_eq!(
        (trial.closing.debit_paise, trial.closing.credit_paise),
        (26_040, 26_040)
    );
    let receivables = trial
        .rows
        .iter()
        .find(|row| row.account_code == "trade_receivables")
        .unwrap();
    assert_eq!(receivables.closing.debit_paise, 12_240);

    let profit = store.profit_and_loss(day(2), day(6)).unwrap();
    assert_eq!(
        (
            profit.revenue_paise,
            profit.cost_of_sales_paise,
            profit.net_profit_paise
        ),
        (18_000, 5_300, 12_700)
    );
    assert_eq!(
        store
            .profit_and_loss(day(4), day(6))
            .unwrap()
            .net_profit_paise,
        0
    );

    let before_sale = store.balance_sheet(day(2)).unwrap();
    assert_eq!(
        (
            before_sale.assets_paise,
            before_sale.liabilities_paise,
            before_sale.equity_paise
        ),
        (7_160, 2_360, 4_800)
    );
    let balance = store.balance_sheet(day(6)).unwrap();
    assert_eq!(
        (
            balance.assets_paise,
            balance.liabilities_paise,
            balance.equity_paise
        ),
        (20_740, 3_240, 17_500)
    );
    assert_eq!(balance.accumulated_earnings_paise, profit.net_profit_paise);
    assert_eq!(balance.difference_paise, 0);

    let cash = store
        .money_book(MoneyAccount::Cash, day(2), day(6), 5, 0)
        .unwrap();
    assert_eq!(
        (cash.opening_paise, cash.receipts_paise, cash.closing_paise),
        (0, 4_000, 4_000)
    );
    let bank = store
        .money_book(MoneyAccount::Bank, day(5), day(6), 1, 1)
        .unwrap();
    assert_eq!(
        (
            bank.receipts_paise,
            bank.payments_paise,
            bank.closing_paise,
            bank.entry_count
        ),
        (5_000, 2_360, 2_640, 2)
    );
    assert_eq!(bank.rows[0].source_id, outgoing.id.to_string());
    assert_eq!(bank.rows[0].running_balance_paise, 2_640);
    assert_eq!(bank.rows[0].reference.as_deref(), Some("Supplier transfer"));
    let empty_page = store
        .money_book(MoneyAccount::Bank, day(6), day(6), 1, 2)
        .unwrap();
    assert_eq!(
        (empty_page.opening_paise, empty_page.closing_paise),
        (5_000, 2_640)
    );
    assert!(empty_page.rows.is_empty());
    assert!(store.trial_balance(day(6), day(2)).is_err());
}

fn credit_note(
    invoice_id: Uuid,
    series_id: Uuid,
    note_date: NaiveDate,
    adjustment: CreditAdjustment,
    tax_treatment: CreditTaxTreatment,
) -> CreditNoteInput {
    CreditNoteInput {
        request_id: Uuid::new_v4(),
        invoice_id,
        series_id,
        note_date,
        tax_treatment,
        reason: "Agreed correction".into(),
        lines: vec![CreditLineInput {
            line_position: 1,
            adjustment,
        }],
    }
}

fn credit_copy(input: &CreditNoteInput) -> CreditNoteInput {
    serde_json::from_value(json!(input)).unwrap()
}

#[test]
fn product_margins_trace_receipt_costs_across_transfers_returns_and_comparison_dates() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let day = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let product = sale.lines[0].product_id;
    sale.lines[0].quantity_milli = 1000;
    store.post_sale(copy(&sale)).unwrap();

    let supplier_id = supplier(&mut store, true);
    let mut purchase = bill(supplier_id, product);
    purchase.lines[0].itc_status = ItcStatus::Blocked;
    store.post_purchase(purchase).unwrap();
    let receipts = json!(store
        .margin_receipts(
            serde_json::from_value(json!({
                "search":"INV/001","productId":product,"page":0
            }))
            .unwrap()
        )
        .unwrap());
    let receipt = &receipts["receipts"][0];
    assert_eq!(receipt["purchaseCostPaise"], 2000);
    assert_eq!(receipt["nonrecoverableTaxPaise"], 360);
    store
        .set_purchase_receipt_cost(
            serde_json::from_value(json!({
                "lotId":receipt["lotId"],"amountPaise":1000,"description":"Freight"
            }))
            .unwrap(),
        )
        .unwrap();

    let depot = store.add_stock_location("Margin Depot").unwrap();
    store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":null,"toLocationId":depot,
        "date":day(3),"quantityMilli":4500,"reason":"Margin test transfer"
    })).unwrap()).unwrap();
    let series = store.create_credit_note_series(day(3), "MAR-CN").unwrap();
    sale.invoice_date = day(4);
    sale.location_id = Some(depot);
    sale.request_id = Uuid::new_v4();
    sale.lines[0].quantity_milli = 4000;
    sale.lines[0].discount_paise = 400;
    let invoice = store.post_sale(copy(&sale)).unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            day(5),
            CreditAdjustment::GoodsReturn {
                quantity_milli: 3500,
            },
            gst_credit(),
        ))
        .unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            day(6),
            CreditAdjustment::PriceCorrection { net_paise: 150 },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();

    sale.request_id = Uuid::new_v4();
    sale.location_id = None;
    sale.invoice_date = day(7);
    sale.lines[0].quantity_milli = 200;
    sale.lines[0].discount_paise = 0;
    let cancelled = store.post_sale(sale).unwrap();
    store
        .cancel_sales_invoice(cancellation_input(cancelled.id, day(8)), false)
        .unwrap();

    assert!(store.set_minimum_product_margin(10001).is_err());
    store.set_minimum_product_margin(6000).unwrap();
    let report = |from, through| {
        json!(store
            .product_margins(
                serde_json::from_value(json!({
                    "period":{"from":day(from),"through":day(through)},
                    "comparison":{"from":day(1),"through":day(1)},"productId":product
                }))
                .unwrap()
            )
            .unwrap())
    };
    let main = report(4, 8);
    let row = &main["rows"][0];
    assert_eq!(main["minimumBps"], 6000);
    assert_eq!(row["comparison"]["grossProfitPaise"], 2800);
    assert_eq!(row["comparison"]["marginBps"], 7000);
    assert_eq!(
        row["current"],
        json!({
            "quantityMilli":500,"netSalesPaise":1800,"sellingPricePaise":3600,"purchaseCostPaise":500,
            "nonrecoverableTaxPaise":90,"extraPurchaseCostPaise":250,"additionalCostPaise":340,
            "grossProfitPaise":960,"marginBps":5333
        })
    );
    assert_eq!(row["lowMargin"], true);
    let cancellation = report(8, 8);
    assert_eq!(
        cancellation["rows"][0]["current"]["extraPurchaseCostPaise"],
        -100
    );
    assert!(cancellation["rows"][0]["current"]["marginBps"].is_null());
    assert_eq!(cancellation["rows"][0]["lowMargin"], false);
    let audit_count: i64 = store
        .db
        .query_row(
            "SELECT count(*) FROM audit_events WHERE entity_type IN (
        'purchase_receipt_cost','product_margin_settings')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(audit_count, 2);
}

fn gst_credit() -> CreditTaxTreatment {
    CreditTaxTreatment::Gst {
        eligibility_reference: "Test approval reference".into(),
        annual_return_filed_on: None,
    }
}

#[test]
fn pilot_upgrades_previous_books_on_disk_and_restores_the_pre_upgrade_backup() {
    check_pilot_upgrade_from_schema(22);
}

#[test]
fn pilot_upgrades_ledgerlit_021_books_on_disk() {
    check_pilot_upgrade_from_schema(24);
}

#[test]
fn pilot_upgrades_ledgerlit_023_books_on_disk() {
    check_pilot_upgrade_from_schema(25);
}

fn check_pilot_upgrade_from_schema(schema: usize) {
    let temp = std::env::temp_dir().join(format!("ledgerlit-pilot-test-{}", Uuid::new_v4()));
    std::fs::create_dir(&temp).unwrap();
    let database = temp.join("ledgerlit.sqlite3");
    let restored_path = temp.join("restored.sqlite3");
    let mut db = Connection::open(&database).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    let device_id = migrate_to(&mut db, schema).unwrap();
    let mut previous = Store {
        db,
        device_id,
        signed_in: None,
        login_attempts: HashMap::new(),
    };
    // Let today's posting code seed a pre-orders database. Temporary views are
    // scoped to this connection and do not enter the legacy books or backup.
    previous.db.execute_batch(
        "CREATE TEMP VIEW sales_orders AS SELECT '' company_id,'' id,NULL location_id,'' expires_on,'' status WHERE 0;
         CREATE TEMP VIEW sales_order_reservations AS SELECT '' company_id,'' order_id,'' product_id,0 quantity_milli WHERE 0;
         CREATE TEMP VIEW customer_billing_policies AS SELECT '' company_id,'' customer_id,0 revision,NULL credit_limit_paise,0 enforce_limit,'manual' payment_term,NULL term_days,'[]' pricing_json WHERE 0;
         CREATE TEMP VIEW product_categories AS SELECT '' company_id,'' product_id,'' category_id WHERE 0;
         CREATE TEMP VIEW business_labels AS SELECT '' company_id,'' id,'' name WHERE 0;",
    ).unwrap();
    let (owner, sale) = dated_fixture(&mut previous, "2024-04-01", "2024-09-01");
    let month = sale.invoice_date;
    let product = sale.lines[0].product_id;
    previous
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    let supplier_id = supplier(&mut previous, true);
    let mut purchase = bill(supplier_id, product);
    purchase.bill_date = month;
    let purchase = previous.post_purchase(purchase).unwrap();
    let invoice = previous.post_sale(sale).unwrap();
    let expected_stock = balance(&previous);
    let update_backup = crate::storage::backup::create_update_backup(&temp)
        .unwrap()
        .unwrap();
    let snapshot =
        Connection::open_with_flags(&update_backup, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    assert_eq!(
        snapshot
            .pragma_query_value(None, "user_version", |row| row.get::<_, usize>(0))
            .unwrap(),
        schema
    );
    drop(snapshot);
    previous
        .db
        .pragma_update(None, "journal_mode", "DELETE")
        .unwrap();
    let archive = previous.create_backup().unwrap();
    drop(previous);

    let sign_in = |store: &mut Store| {
        store
            .sign_in(
                owner.company_id.parse().unwrap(),
                owner.user_id.parse().unwrap(),
                "example-password",
            )
            .unwrap();
    };
    let check_books = |store: &Store| {
        assert_eq!(balance(store), expected_stock);
        assert_eq!(
            store.sales_invoice(invoice.id).unwrap()["invoiceNumber"],
            invoice.invoice_number
        );
        assert_eq!(
            store.purchase_bill(purchase.id).unwrap()["supplierReference"],
            purchase.supplier_reference
        );
        let payable = store
            .outstanding_documents(
                PaymentDirection::SupplierPayment,
                month,
                Some(supplier_id),
                10,
                0,
            )
            .unwrap();
        assert_eq!(payable[0].outstanding_paise, purchase.payable_paise);
        assert_eq!(store.balance_sheet(month).unwrap().difference_paise, 0);
        let pack = json!(store
            .auditor_pack(
                &owner.company_id,
                PreflightInput {
                    month,
                    preceding_aggregate_turnover_paise: Some(0),
                },
                None
            )
            .unwrap());
        assert_eq!(pack["invoices"][0]["id"], json!(invoice.id));
        assert_eq!(pack["appVersion"], env!("CARGO_PKG_VERSION"));
    };
    let mut upgraded = Store::open(&database).unwrap();
    sign_in(&mut upgraded);
    check_books(&upgraded);
    let mut restored = Store::open(&restored_path).unwrap();
    let backup = json!(restored.inspect_backup(&archive).unwrap());
    assert!(restored
        .restore_backup(&archive, backup["checksum"].as_str().unwrap(), &temp)
        .unwrap()
        .is_none());
    sign_in(&mut restored);
    check_books(&restored);
    drop(restored);
    let update_restored_path = temp.join("update-restored.sqlite3");
    std::fs::copy(&update_backup, &update_restored_path).unwrap();
    let mut update_restored = Store::open(&update_restored_path).unwrap();
    sign_in(&mut update_restored);
    check_books(&update_restored);
    drop(update_restored);
    drop(upgraded);
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn backup_restores_posted_books_and_preserves_a_recovery_copy() {
    let temp = std::env::temp_dir().join(format!("ledgerlit-backup-test-{}", Uuid::new_v4()));
    std::fs::create_dir(&temp).unwrap();
    let database = temp.join("books.sqlite3");
    let recovery_directory = temp.join("recovery");
    let mut store = Store::open(&database).unwrap();
    let (owner, sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let day = sale.invoice_date;
    let invoice = store.post_sale(sale).unwrap();
    let series = store.create_credit_note_series(day, "CN").unwrap();
    let returned = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            day,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 1_000,
            },
            gst_credit(),
        ))
        .unwrap();
    let stock_at_backup = balance(&store);
    let balance_at_backup = store
        .outstanding_documents(PaymentDirection::CustomerReceipt, day, None, 10, 0)
        .unwrap()[0]
        .outstanding_paise;
    let auditor = store.grant_auditor("Review account", "654321").unwrap();
    let archive = store.create_backup().unwrap();
    let info = json!(store.inspect_backup(&archive).unwrap());
    assert_eq!(info["companyName"], "Example Trading");
    assert_eq!(info["companyId"], owner.company_id);
    let original_device = store.device_id.clone();
    let later = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            day,
            CreditAdjustment::PriceCorrection { net_paise: 500 },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    let mut corrupted = archive.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    assert!(
        matches!(store.inspect_backup(&corrupted), Err(Error::Invalid(message)) if message.contains("checksum"))
    );
    assert!(store
        .restore_backup(&archive, "incorrect", &recovery_directory)
        .is_err());
    assert!(store.sales_credit_note(later.id).is_ok());
    assert!(!recovery_directory.exists());
    let checksum = info["checksum"].as_str().unwrap();
    let recovery = store
        .restore_backup(&archive, checksum, &recovery_directory)
        .unwrap()
        .unwrap();
    assert!(store.active_account().is_err());
    let sign_in_owner = |store: &mut Store| {
        store
            .sign_in(
                owner.company_id.parse().unwrap(),
                owner.user_id.parse().unwrap(),
                "example-password",
            )
            .unwrap();
    };
    sign_in_owner(&mut store);
    assert!(store.sales_invoice(invoice.id).is_ok());
    assert!(store.sales_credit_note(returned.id).is_ok());
    assert!(store.sales_credit_note(later.id).is_err());
    assert_eq!(stock_at_backup, balance(&store));
    assert_eq!(
        balance_at_backup,
        store
            .outstanding_documents(PaymentDirection::CustomerReceipt, day, None, 10, 0)
            .unwrap()[0]
            .outstanding_paise
    );
    assert_eq!(store.device_id, original_device);
    // The restored books are durable and the original connection releases its exclusive lock.
    let reopened = Store::open(&database).unwrap();
    drop(reopened);
    drop(store);

    let mut new_installation =
        Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let destination_device = new_installation.device_id.clone();
    let recovery_bytes = std::fs::read(&recovery).unwrap();
    let info = json!(new_installation.inspect_backup(&recovery_bytes).unwrap());
    assert!(new_installation
        .restore_backup(
            &recovery_bytes,
            info["checksum"].as_str().unwrap(),
            &recovery_directory
        )
        .unwrap()
        .is_none());
    assert_eq!(new_installation.device_id, destination_device);
    new_installation
        .sign_in(
            owner.company_id.parse().unwrap(),
            auditor.user_id.parse().unwrap(),
            "654321",
        )
        .unwrap();
    assert!(new_installation.sales_invoice(invoice.id).is_ok());
    assert!(matches!(
        new_installation.create_credit_note_series(day, "REVIEW"),
        Err(Error::OwnerRequired)
    ));
    sign_in_owner(&mut new_installation);
    assert!(new_installation.sales_credit_note(later.id).is_ok());
    std::fs::remove_file(recovery).unwrap();
    std::fs::remove_dir(recovery_directory).unwrap();
    std::fs::remove_file(database).unwrap();
    std::fs::remove_dir(temp).unwrap();
}

#[test]
fn credit_note_preview_rolls_back_stock_and_checks_the_review_before_posting() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let day = sale.invoice_date;
    let invoice = store.post_sale(sale).unwrap();
    let series = store.create_credit_note_series(day, "CN").unwrap();
    let draft = credit_note(
        invoice.id,
        series,
        day,
        CreditAdjustment::GoodsReturn {
            quantity_milli: 1_000,
        },
        gst_credit(),
    );
    let counts = |store: &Store| -> (i64, i64, i64) {
        store
            .db
            .query_row(
                "SELECT (SELECT count(*) FROM sales_credit_notes),
             (SELECT count(*) FROM journal_lines WHERE source_type='sales_credit_note'),
             (SELECT next_number FROM invoice_series WHERE id=?1)",
                [series.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    };
    let original_stock = balance(&store);
    let preview = store
        .preview_sales_credit_note(credit_copy(&draft))
        .unwrap();
    assert_eq!(preview.net_paise, 4_000);
    assert_eq!(preview.tax_paise, 720);
    assert_eq!(preview.stock_restored_paise, 1_200);
    assert_eq!(balance(&store), original_stock);
    assert_eq!(counts(&store), (0, 0, 1));

    let correction = credit_note(
        invoice.id,
        series,
        day,
        CreditAdjustment::PriceCorrection { net_paise: 500 },
        CreditTaxTreatment::Commercial,
    );
    let commercial = store
        .preview_sales_credit_note(credit_copy(&correction))
        .unwrap();
    assert_eq!(
        (
            commercial.net_paise,
            commercial.tax_paise,
            commercial.stock_restored_paise
        ),
        (500, 0, 0)
    );
    store
        .post_reviewed_credit_note(correction, commercial)
        .unwrap();
    assert!(matches!(
        store.post_reviewed_credit_note(credit_copy(&draft), preview),
        Err(Error::Invalid(message)) if message.contains("since review")
    ));
    assert_eq!(balance(&store), original_stock);
    let updated = store
        .preview_sales_credit_note(credit_copy(&draft))
        .unwrap();
    assert_eq!((updated.net_paise, updated.tax_paise), (3_800, 684));
    let posted = store
        .post_reviewed_credit_note(credit_copy(&draft), updated)
        .unwrap();
    let retry = store
        .preview_sales_credit_note(credit_copy(&draft))
        .unwrap();
    assert_eq!(
        store.post_reviewed_credit_note(draft, retry).unwrap(),
        posted
    );
    assert_eq!(counts(&store).0, 2);
    assert_eq!(counts(&store).2, 3);
    assert_eq!(balance(&store).0, original_stock.0 + 1_000);
}

#[test]
fn partial_goods_return_restores_original_fifo_cost_and_rolls_back_on_late_failure() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    store
        .post_purchase(bill(supplier_id, sale.lines[0].product_id))
        .unwrap();
    let day = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    let series = store.create_credit_note_series(day(3), "CN").unwrap();
    sale.invoice_date = day(3);
    sale.lines[0].quantity_milli = 4_500;
    let invoice = store.post_sale(sale).unwrap();
    assert_eq!(balance(&store), (1_500, 1_500));
    let note = credit_note(
        invoice.id,
        series,
        day(4),
        CreditAdjustment::GoodsReturn {
            quantity_milli: 4_200,
        },
        gst_credit(),
    );
    store
        .db
        .execute_batch(
            "CREATE TRIGGER fail_credit_audit BEFORE INSERT ON audit_events
        WHEN NEW.entity_type='sales_credit_note' BEGIN SELECT RAISE(ABORT,'test failure'); END;",
        )
        .unwrap();
    assert!(store.post_sales_credit_note(credit_copy(&note)).is_err());
    assert_eq!(balance(&store), (1_500, 1_500));
    assert!(store.sales_credit_note(note.request_id).is_err());
    assert_eq!(posted_amount(&store, note.request_id, "inventory"), (0, 0));
    store
        .db
        .execute_batch("DROP TRIGGER fail_credit_audit")
        .unwrap();

    let result = store.post_sales_credit_note(credit_copy(&note)).unwrap();
    assert_eq!(result.note_number, "CN/000001");
    assert_eq!(
        (
            result.net_paise,
            result.tax_paise,
            result.stock_restored_paise
        ),
        (16_800, 3_024, 5_000)
    );
    assert_eq!(balance(&store), (5_700, 6_500));
    assert_eq!(
        posted_amount(&store, result.id, "cost_of_goods_sold"),
        (0, 5_000)
    );
    assert_eq!(posted_amount(&store, result.id, "output_cgst"), (1_512, 0));
    assert_eq!(store.post_sales_credit_note(note).unwrap().id, result.id);
    let issue_count: i64 = store
        .db
        .query_row(
            "SELECT count(DISTINCT return_of_movement_id)
        FROM stock_movements WHERE source_id=?",
            [result.id.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(issue_count, 2);
    let excessive = credit_note(
        invoice.id,
        series,
        day(5),
        CreditAdjustment::GoodsReturn {
            quantity_milli: 301,
        },
        gst_credit(),
    );
    assert!(store
        .post_sales_credit_note(excessive)
        .unwrap_err()
        .to_string()
        .contains("quantity"));
    let last = credit_note(
        invoice.id,
        series,
        day(5),
        CreditAdjustment::GoodsReturn {
            quantity_milli: 300,
        },
        gst_credit(),
    );
    let last = store.post_sales_credit_note(last).unwrap();
    assert_eq!(last.note_number, "CN/000002");
    assert_eq!(
        (
            last.total_paise + result.total_paise,
            last.stock_restored_paise
        ),
        (invoice.total_paise, 300)
    );
    assert_eq!(balance(&store), (6_000, 6_800));
}

#[test]
fn commercial_price_credit_leaves_stock_and_tax_unchanged_and_records_refund_due() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let invoice = store.post_sale(sale).unwrap();
    let direction = PaymentDirection::CustomerReceipt;
    let payment_day = NaiveDate::from_ymd_opt(2017, 7, 2).unwrap();
    store
        .post_payment(payment(
            direction,
            customer,
            invoice.id,
            2,
            PaymentMode::Cash,
            11_000,
        ))
        .unwrap();
    let date = NaiveDate::from_ymd_opt(2017, 7, 3).unwrap();
    let series = store.create_credit_note_series(date, "CN").unwrap();
    let stock = balance(&store);
    let note = credit_note(
        invoice.id,
        series,
        date,
        CreditAdjustment::PriceCorrection { net_paise: 1_200 },
        CreditTaxTreatment::Commercial,
    );
    let result = store.post_sales_credit_note(note).unwrap();
    assert_eq!(
        (
            result.tax_paise,
            result.receivable_credit_paise,
            result.refund_payable_paise
        ),
        (0, 800, 400)
    );
    assert_eq!(balance(&store), stock);
    assert_eq!(
        posted_amount(&store, result.id, "customer_refunds_payable"),
        (0, 400)
    );
    assert_eq!(posted_amount(&store, result.id, "output_cgst"), (0, 0));
    assert_eq!(
        store
            .outstanding_documents(direction, payment_day, None, 10, 0)
            .unwrap()[0]
            .outstanding_paise,
        800
    );
    assert!(store
        .outstanding_documents(direction, date, None, 10, 0)
        .unwrap()
        .is_empty());
    assert!(store
        .post_payment(payment(
            direction,
            customer,
            invoice.id,
            3,
            PaymentMode::Cash,
            1
        ))
        .is_err());
    assert_eq!(store.balance_sheet(date).unwrap().difference_paise, 0);
}

#[test]
fn credit_for_locked_invoice_posts_in_open_period_and_updates_only_future_balances() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let customer = sale.customer_id;
    let invoice = store.post_sale(sale).unwrap();
    let original = store.sales_invoice(invoice.id).unwrap();
    let july = store.create_filing_period(invoice.invoice_date).unwrap();
    store
        .db
        .execute(
            "UPDATE filing_periods SET gstr1_exported_at=?1 WHERE id=?2",
            params![now(), july.id],
        )
        .unwrap();
    store.mark_period_filed(invoice.invoice_date).unwrap();
    let august = NaiveDate::from_ymd_opt(2017, 8, 1).unwrap();
    let series = store.create_credit_note_series(august, "CN").unwrap();
    let mut note = credit_note(
        invoice.id,
        series,
        invoice.invoice_date,
        CreditAdjustment::PriceCorrection { net_paise: 1_000 },
        gst_credit(),
    );
    assert!(store
        .post_sales_credit_note(credit_copy(&note))
        .unwrap_err()
        .to_string()
        .contains("locked"));
    note.note_date = august;
    let credit = store.post_sales_credit_note(note).unwrap();
    assert_eq!(credit.total_paise, 1_180);
    assert_eq!(store.sales_invoice(invoice.id).unwrap(), original);
    assert_eq!(
        store.sales_credit_note(credit.id).unwrap()["invoiceNumber"],
        invoice.invoice_number
    );
    let direction = PaymentDirection::CustomerReceipt;
    let before = store
        .outstanding_documents(direction, invoice.invoice_date, Some(customer), 10, 0)
        .unwrap();
    let after = store
        .outstanding_documents(direction, august, Some(customer), 10, 0)
        .unwrap();
    assert_eq!(before[0].outstanding_paise, 11_800);
    assert_eq!(
        (after[0].credited_paise, after[0].outstanding_paise),
        (1_180, 10_620)
    );
    assert_eq!(
        store
            .profit_and_loss(august, august)
            .unwrap()
            .net_profit_paise,
        -1_000
    );
}

fn preflight(store: &Store, month: NaiveDate, turnover: Option<i64>) -> Value {
    json!(store
        .gstr1_preflight(PreflightInput {
            month,
            preceding_aggregate_turnover_paise: turnover,
        })
        .unwrap())
}

fn preflight_has(report: &Value, code: &str) -> bool {
    report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue["code"] == code)
}

#[test]
fn quarterly_iff_books_are_available_when_hsn_blocks_the_upload_preview() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-07-01");
    let month = sale.invoice_date;
    sale.customer_id = store
        .create_customer(CustomerInput {
            name: "Registered customer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "Address".into(),
        })
        .unwrap();
    sale.lines[0].quantity_milli = 1_000;
    let invoice = store.post_sale(sale).unwrap();
    let series = store.create_credit_note_series(month, "CN").unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            month,
            CreditAdjustment::PriceCorrection { net_paise: 500 },
            gst_credit(),
        ))
        .unwrap();
    store
        .set_gstr1_filing_frequency(month, FilingFrequency::Quarterly)
        .unwrap();
    let review = preflight(&store, month, Some(0));
    assert!(preflight_has(&review, "missing_hsn_sac"));
    assert!(review["previewJson"].is_null());
    let records = review["iffBooks"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    let invoice = records.iter().find(|row| row["kind"] == "invoice").unwrap();
    let credit = records.iter().find(|row| row["kind"] == "credit").unwrap();
    assert_eq!(invoice["complete"], true);
    assert_eq!(invoice["rates"][0]["cgstPaise"], 360);
    assert_eq!(credit["complete"], true);
    assert_eq!(credit["rates"][0]["taxablePaise"], 500);
}

#[test]
fn gstr1_uses_each_companys_effective_frequency_and_keeps_auditor_packs_monthly() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-06-01");
    let june = sale.invoice_date;
    let july = june.checked_add_months(chrono::Months::new(1)).unwrap();
    let august = june.checked_add_months(chrono::Months::new(2)).unwrap();
    let september = june.checked_add_months(chrono::Months::new(3)).unwrap();
    let october = june.checked_add_months(chrono::Months::new(4)).unwrap();
    store
        .set_product_filing_codes(sale.lines[0].product_id, "0101", "NOS")
        .unwrap();
    sale.lines[0].quantity_milli = 500;
    for month in [june, july, august, september, october] {
        sale.invoice_date = month;
        sale.request_id = Uuid::new_v4();
        store.post_sale(copy(&sale)).unwrap();
    }
    let turnover = Some(0);
    assert_eq!(preflight(&store, august, turnover)["documentsReviewed"], 1);
    store
        .set_gstr1_filing_frequency(august, FilingFrequency::Quarterly)
        .unwrap();
    store
        .set_gstr1_filing_frequency(october, FilingFrequency::Monthly)
        .unwrap();
    assert_eq!(
        store.gstr1_filing_frequency(june).unwrap(),
        FilingFrequency::Monthly
    );
    assert_eq!(
        store.gstr1_filing_frequency(july).unwrap(),
        FilingFrequency::Quarterly
    );
    assert_eq!(
        store.gstr1_filing_frequency(october).unwrap(),
        FilingFrequency::Monthly
    );
    let quarter = preflight(&store, august, turnover);
    assert_eq!(quarter["month"], "2026-08-01");
    assert_eq!(quarter["from"], "2026-07-01");
    assert_eq!(quarter["through"], "2026-09-30");
    assert_eq!(quarter["documentsReviewed"], 3);
    let preview: Value = serde_json::from_str(quarter["previewJson"].as_str().unwrap()).unwrap();
    assert_eq!(preview["fp"], "092026");
    assert_eq!(preview["b2cs"][0]["txval"].to_string(), "60.00");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["qty"].to_string(), "1.500");
    assert_eq!(preflight(&store, october, turnover)["documentsReviewed"], 1);
    let pack = json!(store
        .auditor_pack(
            &owner.company_id,
            PreflightInput {
                month: august,
                preceding_aggregate_turnover_paise: turnover,
            },
            None,
        )
        .unwrap());
    assert_eq!(pack["preflight"]["documentsReviewed"], 1);
    assert_eq!(pack["gstr3b"]["from"], "2026-07-01");
    assert_eq!(pack["gstr3b"]["through"], "2026-09-30");
    assert!(pack["preflight"]["previewJson"].is_null());

    let auditor = store.grant_auditor("Review account", "654321").unwrap();
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            auditor.user_id.parse().unwrap(),
            "654321",
        )
        .unwrap();
    assert!(matches!(
        store.set_gstr1_filing_frequency(august, FilingFrequency::Monthly),
        Err(Error::OwnerRequired)
    ));
    assert_eq!(
        store.gstr1_filing_frequency(august).unwrap(),
        FilingFrequency::Quarterly
    );
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            owner.user_id.parse().unwrap(),
            "example-password",
        )
        .unwrap();
    let (_, second) = dated_fixture(&mut store, "2026-04-01", "2026-08-01");
    assert_eq!(
        store.gstr1_filing_frequency(second.invoice_date).unwrap(),
        FilingFrequency::Monthly
    );
}

#[test]
fn gstr3b_groups_posted_activity_and_claims_by_filing_period() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2024-04-01", "2024-07-01");
    let july = sale.invoice_date;
    let august = NaiveDate::from_ymd_opt(2024, 8, 1).unwrap();
    let september = NaiveDate::from_ymd_opt(2024, 9, 1).unwrap();
    let october = NaiveDate::from_ymd_opt(2024, 10, 1).unwrap();
    let product = sale.lines[0].product_id;
    let supplier_id = supplier(&mut store, true);
    let mut rcm = bill(supplier_id, product);
    rcm.bill_date = july;
    rcm.reverse_charge = true;
    let rcm = store.post_purchase(rcm).unwrap();
    sale.lines[0].quantity_milli = 1_000;
    sale.place_of_supply = "29".into();
    let invoice = store.post_sale(copy(&sale)).unwrap();
    let series = store.create_credit_note_series(july, "CN").unwrap();
    let note = store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            august,
            CreditAdjustment::PriceCorrection { net_paise: 500 },
            gst_credit(),
        ))
        .unwrap();
    sale.invoice_date = september;
    sale.request_id = Uuid::new_v4();
    sale.lines[0].treatment = SupplyTreatment::Exempt;
    store.post_sale(sale).unwrap();

    let heads =
        |amount| json!({"cgstPaise":amount,"sgstPaise":amount,"utgstPaise":0,"igstPaise":0});
    store.record_gst_cash_deposit(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"date":july,"mode":"bank","reference":"CIN-001","tax":heads(90)
    })).unwrap()).unwrap();
    store
        .post_rcm_settlement(
            serde_json::from_value(json!({
                "requestId":Uuid::new_v4(),"date":august,"reference":"OFFSET-001",
                "allocations":[{"billId":rcm.id,"tax":heads(90)}]
            }))
            .unwrap(),
        )
        .unwrap();
    store
        .record_purchase_itc(
            serde_json::from_value(json!({
                "requestId":Uuid::new_v4(),"billId":rcm.id,"date":august,"tax":heads(60),
                "reason":"Verified bill and settlement","filing":null
            }))
            .unwrap(),
        )
        .unwrap();
    store
        .record_purchase_itc(
            serde_json::from_value(json!({
                "requestId":Uuid::new_v4(),"billId":rcm.id,"date":october,"tax":heads(30),
                "reason":"Included in return","filing":{"period":september,"reference":"RETURN-001"}
            }))
            .unwrap(),
        )
        .unwrap();

    let report = |store: &Store, month| json!(store.gstr3b_working_report(month).unwrap());
    let summary = |report: &Value, section| {
        report["summary"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["section"] == section)
            .cloned()
            .unwrap_or(Value::Null)
    };
    let monthly = report(&store, august);
    assert_eq!(monthly["frequency"], "monthly");
    assert_eq!(
        summary(&monthly, "taxable_outward")["amounts"]["igstPaise"],
        -90
    );
    assert_eq!(
        summary(&monthly, "reverse_charge_settled")["amounts"]["cgstPaise"],
        90
    );
    assert!(summary(&monthly, "reverse_charge_due").is_null());
    assert!(summary(&monthly, "claimed_rcm_itc").is_null());

    store
        .set_gstr1_filing_frequency(july, FilingFrequency::Quarterly)
        .unwrap();
    let quarter = report(&store, august);
    assert_eq!(quarter["from"], "2024-07-01");
    assert_eq!(quarter["through"], "2024-09-30");
    assert_eq!(quarter["filingMonth"], "2024-09-01");
    assert_eq!(quarter["issues"], json!([]));
    assert_eq!(
        summary(&quarter, "taxable_outward")["amounts"]["netPaise"],
        3500
    );
    assert_eq!(summary(&quarter, "nil_exempt")["amounts"]["netPaise"], 4000);
    let interstate = summary(&quarter, "interstate_unregistered");
    assert_eq!(interstate["placeOfSupply"], "29");
    assert_eq!(interstate["amounts"]["igstPaise"], 630);
    assert_eq!(interstate["records"], 2);
    assert_eq!(
        summary(&quarter, "reverse_charge_due")["amounts"]["cgstPaise"],
        180
    );
    for (section, amount) in [
        ("claimed_rcm_itc", 30),
        ("reviewed_rcm_itc", 30),
        ("itc_pending_review", 30),
        ("itc_awaiting_rcm_payment", 90),
    ] {
        assert_eq!(summary(&quarter, section)["amounts"]["cgstPaise"], amount);
    }
    let details = quarter["details"].as_array().unwrap();
    assert!(details.iter().any(|row| row["section"] == "taxable_outward"
        && row["id"] == json!(note.id)
        && row["kind"] == "credit"
        && row["amounts"]["netPaise"] == -500));
    assert!(details.iter().any(|row| row["section"] == "claimed_rcm_itc"
        && row["id"] == json!(rcm.id)
        && row["date"] == "2024-10-01"
        && row["postingReference"] == "RETURN-001"));
}

#[test]
fn supplier_credit_splits_paid_return_and_supports_cash_bank_and_bill_application() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let product = sale.lines[0].product_id;
    let first = store.post_purchase(bill(supplier_id, product)).unwrap();
    let mut next = bill(supplier_id, product);
    next.supplier_reference = "INV/002".into();
    let second = store.post_purchase(next).unwrap();
    let date = |day| NaiveDate::from_ymd_opt(2017, 7, day).unwrap();
    store
        .post_payment(PaymentInput {
            request_id: Uuid::new_v4(),
            direction: PaymentDirection::SupplierPayment,
            party_id: supplier_id,
            payment_date: date(3),
            mode: PaymentMode::Bank,
            reference: None,
            allocations: vec![AllocationInput {
                document_id: first.id,
                amount_paise: 2000,
            }],
        })
        .unwrap();
    let input = json!({"requestId":Uuid::new_v4(),"billId":first.id,"reference":"CN-SPLIT","noteDate":date(4),
        "reason":"Returned stock","lines":[{"position":1,"quantityMilli":1000}]});
    let preview = store
        .record_purchase_credit(serde_json::from_value(input.clone()).unwrap(), None)
        .unwrap();
    let snapshot = json!(&preview);
    assert_eq!(snapshot["totalPaise"], 1180);
    assert_eq!(snapshot["receivablePaise"], 820);
    store
        .record_purchase_credit(serde_json::from_value(input).unwrap(), Some(preview))
        .unwrap();
    let before = store
        .outstanding_documents(
            PaymentDirection::SupplierPayment,
            date(3),
            Some(supplier_id),
            10,
            0,
        )
        .unwrap();
    assert!(before
        .iter()
        .any(|row| row.document_id == first.id.to_string() && row.outstanding_paise == 360));
    for (mode, bill_id, day, value) in [
        (Some("cash"), None, 5, 120),
        (Some("bank"), None, 6, 200),
        (None, Some(second.id), 7, 500),
    ] {
        let settlement = json!({"requestId":Uuid::new_v4(),"creditNoteId":snapshot["id"],"date":date(day),
            "amountPaise":value,"mode":mode,"targetBillId":bill_id,"reference":"REF","reason":"Confirmed"});
        for _ in 0..2 {
            store
                .settle_supplier_credit(serde_json::from_value(settlement.clone()).unwrap())
                .unwrap();
        }
    }
    let over = json!({"requestId":Uuid::new_v4(),"creditNoteId":snapshot["id"],"date":date(7),
        "amountPaise":1,"mode":"bank","targetBillId":null,"reference":null,"reason":"Confirmed"});
    assert!(store
        .settle_supplier_credit(serde_json::from_value(over).unwrap())
        .is_err());
    assert_eq!(
        json!(store.purchase_credit_notes(first.id).unwrap())[0]["remainingPaise"],
        0
    );
    let after = store
        .outstanding_documents(
            PaymentDirection::SupplierPayment,
            date(7),
            Some(supplier_id),
            10,
            0,
        )
        .unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].document_id, second.id.to_string());
    assert_eq!(after[0].outstanding_paise, 1860);
    let before_apply = store
        .outstanding_documents(
            PaymentDirection::SupplierPayment,
            date(6),
            Some(supplier_id),
            10,
            0,
        )
        .unwrap();
    assert_eq!(before_apply[0].outstanding_paise, 2360);
    let supplier = json!(store
        .party_statement(
            supplier_id,
            crate::storage::reports::PartyKind::Supplier,
            date(2),
            date(7)
        )
        .unwrap());
    assert_eq!(supplier["closingPaise"], 1860);
    assert!(supplier["rows"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["kind"] == "supplier_credit_application"));
    for (account, value) in [(MoneyAccount::Cash, 120), (MoneyAccount::Bank, 200)] {
        let book = json!(store.money_book_export(account, date(5), date(7)).unwrap());
        assert_eq!(
            book["rows"][0]["reference"],
            "Supplier refund · CN-SPLIT · REF"
        );
        assert_eq!(book["rows"][0]["receiptsPaise"], value);
    }
    assert_eq!(store.balance_sheet(date(7)).unwrap().difference_paise, 0);
}

#[test]
fn purchase_credit_rolls_back_preview_and_reconciles_stock_payable_and_itc() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let supplier_id = supplier(&mut store, true);
    let invoice = store.post_purchase(bill(supplier_id, product)).unwrap();
    let day = NaiveDate::from_ymd_opt(2017, 7, 3).unwrap();
    let input = json!({"requestId":Uuid::new_v4(),"billId":invoice.id,"reference":"CN-12","noteDate":day,
        "reason":"Returned damaged stock","lines":[{"position":1,"quantityMilli":1000}]});
    let review = store
        .record_purchase_credit(serde_json::from_value(input.clone()).unwrap(), None)
        .unwrap();
    assert_eq!(json!(&review)["totalPaise"], 1180);
    assert_eq!(balance(&store), (6000, 6800));
    assert!(store.purchase_credit_notes(invoice.id).unwrap().is_empty());
    store
        .record_purchase_credit(serde_json::from_value(input.clone()).unwrap(), Some(review))
        .unwrap();
    assert_eq!(balance(&store), (5000, 5800));
    assert_eq!(store.purchase_credit_notes(invoice.id).unwrap().len(), 1);
    let outstanding = store
        .outstanding_documents(
            PaymentDirection::SupplierPayment,
            day,
            Some(supplier_id),
            20,
            0,
        )
        .unwrap();
    assert_eq!(outstanding[0].credited_paise, 1180);
    assert_eq!(outstanding[0].outstanding_paise, 1180);
    let before = json!(store.purchase_itc_register(invoice.bill_date).unwrap());
    let after = json!(store.purchase_itc_register(day).unwrap());
    assert_eq!(before[0]["pendingReview"]["cgstPaise"], 180);
    assert_eq!(after[0]["pendingReview"]["cgstPaise"], 90);
    let statement = store
        .party_statement(
            supplier_id,
            crate::storage::reports::PartyKind::Supplier,
            invoice.bill_date,
            day,
        )
        .unwrap();
    assert_eq!(json!(statement)["rows"][1]["reference"], "CN-12");
    let match_data = store
        .reconciliation_purchases(&owner.company_id, invoice.bill_date, day)
        .unwrap();
    assert_eq!(json!(match_data)[1]["kind"], "credit_note");
    let again = store
        .record_purchase_credit(serde_json::from_value(input).unwrap(), None)
        .unwrap();
    assert_eq!(json!(again)["totalPaise"], 1180);
}

#[test]
fn recorded_gstr1_locks_entire_quarter_and_keeps_acknowledgement_after_reopen() {
    use super::filing::ReturnForm;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2024-04-01", "2024-07-01");
    let july = sale.invoice_date;
    let august = NaiveDate::from_ymd_opt(2024, 8, 1).unwrap();
    store
        .set_gstr1_filing_frequency(july, FilingFrequency::Quarterly)
        .unwrap();
    let record = json!({"month":august,"form":"gstr1","reference":"ARN-QUARTER",
        "filedOn":"2024-10-11","figures":null});
    let locked = json!(store
        .record_gst_filing(serde_json::from_value(record.clone()).unwrap())
        .unwrap());
    assert_eq!(locked["lockedMonths"], 3);
    assert_eq!(locked["filingMonth"], "2024-09-01");
    assert!(
        matches!(store.post_sale(copy(&sale)),Err(Error::Invalid(message)) if message.contains("locked"))
    );
    assert!(store
        .set_gstr1_filing_frequency(july, FilingFrequency::Monthly)
        .is_err());
    let reopened = json!(store
        .reopen_gstr1(august, "Approved reconciliation correction")
        .unwrap());
    assert_eq!(reopened["lockedMonths"], 0);
    assert_eq!(reopened["record"]["reference"], "ARN-QUARTER");
    sale.invoice_date = august;
    store.post_sale(sale).unwrap();
    store
        .record_gst_filing(serde_json::from_value(record).unwrap())
        .unwrap();
    let third = json!(store.record_gst_filing(serde_json::from_value(json!({
        "month":july,"form":"gstr3b","reference":"ARN-3B","filedOn":"2024-10-20",
        "figures":{"outwardTaxPaise":10,"reverseChargePaise":20,"netItcPaise":-10,"paidCashPaise":30,"paidItcPaise":0}
    })).unwrap()).unwrap());
    assert_eq!(third["record"]["figures"]["netItcPaise"], -10);
    assert_eq!(
        json!(store.gst_filing_status(july, ReturnForm::Gstr1).unwrap())["lockedMonths"],
        3
    );
}

#[test]
fn opening_balances_accept_payments_without_creating_tax_documents() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let date = sale.invoice_date;
    let next = date.succ_opt().unwrap();
    for (party, kind, direction) in [
        (
            sale.customer_id,
            "customer",
            PaymentDirection::CustomerReceipt,
        ),
        (supplier_id, "supplier", PaymentDirection::SupplierPayment),
    ] {
        store.record_opening_balance(serde_json::from_value(json!({
            "partyId":party,"kind":kind,"date":date,"amountPaise":12000,"reference":"Old ledger"
        })).unwrap()).unwrap();
        let rows = store
            .outstanding_documents(direction, date, Some(party), 20, 0)
            .unwrap();
        assert!(rows[0].opening_balance);
        store
            .post_payment(PaymentInput {
                request_id: Uuid::new_v4(),
                direction,
                party_id: party,
                payment_date: next,
                mode: PaymentMode::Bank,
                reference: None,
                allocations: vec![AllocationInput {
                    document_id: rows[0].document_id.parse().unwrap(),
                    amount_paise: 8000,
                }],
            })
            .unwrap();
        assert_eq!(
            store
                .outstanding_documents(direction, next, Some(party), 20, 0)
                .unwrap()[0]
                .outstanding_paise,
            4000
        );
        assert_eq!(
            store
                .outstanding_documents(direction, date, Some(party), 20, 0)
                .unwrap()[0]
                .outstanding_paise,
            12000
        );
    }
    let report = json!(store.gstr3b_working_report(date).unwrap());
    assert_eq!(report["summary"], json!([]));
    assert_eq!(store.balance_sheet(next).unwrap().difference_paise, 0);
}

#[test]
fn backup_scheduler_keeps_verified_copies_and_respects_the_interval() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let directory =
        std::env::temp_dir().join(format!("ledgerlit-schedule-test-{}", Uuid::new_v4()));
    let date = sale.invoice_date;
    assert!(!store.run_scheduled_backup(&directory, date).unwrap());
    let status = json!(store.set_backup_schedule(&directory, 7, true).unwrap());
    assert_eq!(status["enabled"], true);
    assert!(store.run_scheduled_backup(&directory, date).unwrap());
    assert!(!store
        .run_scheduled_backup(&directory, date.succ_opt().unwrap())
        .unwrap());
    let next = date + chrono::Days::new(7);
    assert!(store.run_scheduled_backup(&directory, next).unwrap());
    let folder = status["folder"].as_str().unwrap();
    let backups = std::fs::read_dir(folder)
        .unwrap()
        .collect::<std::io::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(backups.len(), 2);
    for backup in backups {
        store
            .inspect_backup(&std::fs::read(backup.path()).unwrap())
            .unwrap();
        std::fs::remove_file(backup.path()).unwrap();
    }
    std::fs::remove_dir(folder).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn gstr1_table_8_uses_explicit_line_treatment_and_reconciles_hsn() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let month = sale.invoice_date;
    let product = sale.lines[0].product_id;
    let consumer = sale.customer_id;
    let registered = store
        .create_customer(CustomerInput {
            name: "Registered buyer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "Address".into(),
        })
        .unwrap();
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    sale.lines[0].quantity_milli = 500;
    for (buyer, place, treatment) in [
        (consumer, "27", SupplyTreatment::NilRated),
        (consumer, "29", SupplyTreatment::Exempt),
        (registered, "27", SupplyTreatment::NonGst),
        (registered, "29", SupplyTreatment::NilRated),
    ] {
        sale.customer_id = buyer;
        sale.place_of_supply = place.into();
        sale.lines[0].treatment = treatment;
        sale.request_id = Uuid::new_v4();
        let posted = store.post_sale(copy(&sale)).unwrap();
        assert_eq!(posted.tax_paise, 0);
        assert_eq!(
            store.sales_invoice(posted.id).unwrap()["documentType"],
            "bill_of_supply"
        );
    }

    sale.customer_id = consumer;
    sale.place_of_supply = "27".into();
    sale.lines[0].treatment = SupplyTreatment::Exempt;
    sale.lines.push(SaleLineInput {
        product_id: product,
        quantity_milli: 500,
        discount_paise: 0,
        treatment: SupplyTreatment::Taxable,
    });
    sale.request_id = Uuid::new_v4();
    let mixed = store.post_sale(sale).unwrap();
    assert_eq!(mixed.tax_paise, 360);
    assert_eq!(
        store.sales_invoice(mixed.id).unwrap()["documentType"],
        "invoice_cum_bill_of_supply"
    );

    let report = preflight(&store, month, Some(0));
    let preview: Value = serde_json::from_str(report["previewJson"].as_str().unwrap()).unwrap();
    let rows = preview["nil"]["inv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["sply_ty"].as_str().unwrap(), row))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows["INTRAB2B"]["ngsup_amt"].to_string(), "20.00");
    assert_eq!(rows["INTRAB2C"]["nil_amt"].to_string(), "20.00");
    assert_eq!(rows["INTRAB2C"]["expt_amt"].to_string(), "20.00");
    assert_eq!(rows["INTRB2B"]["nil_amt"].to_string(), "20.00");
    assert_eq!(rows["INTRB2C"]["expt_amt"].to_string(), "20.00");
    assert_eq!(preview["b2cs"][0]["txval"].to_string(), "20.00");
    assert!(preview.get("b2b").is_none());
    assert!(preview.get("b2cl").is_none());
    assert_eq!(preview["hsn"]["hsn_b2b"][0]["txval"].to_string(), "40.00");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["rt"].to_string(), "0.00");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["txval"].to_string(), "60.00");
    assert_eq!(preview["hsn"]["hsn_b2c"][1]["txval"].to_string(), "20.00");
    assert_eq!(report["difference"]["netPaise"], 0);
}

#[test]
fn september_preview_groups_posted_sales_and_keeps_exact_decimals() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let month = sale.invoice_date;
    let turnover = Some(5_000_000_000);
    let product = sale.lines[0].product_id;
    sale.lines[0].quantity_milli = 1_250;
    sale.lines[0].discount_paise = 71;
    store.post_sale(copy(&sale)).unwrap();
    let blocked = preflight(&store, month, turnover);
    assert!(preflight_has(&blocked, "missing_hsn_sac"));
    assert!(blocked["previewJson"].is_null());
    store
        .record_invoice_line_filing_codes(sale.request_id, 1, "0101", "NOS", "Classified")
        .unwrap();
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    sale.request_id = Uuid::new_v4();
    sale.lines[0].quantity_milli = 750;
    sale.lines[0].discount_paise = 0;
    store.post_sale(copy(&sale)).unwrap();
    sale.customer_id = store
        .create_customer(CustomerInput {
            name: "Business buyer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "Example address".into(),
        })
        .unwrap();
    sale.series_id = store.create_invoice_series(month, "BUS").unwrap();
    sale.request_id = Uuid::new_v4();
    sale.lines[0].quantity_milli = 1_000;
    store.post_sale(sale).unwrap();

    let report = preflight(&store, month, turnover);
    assert_eq!(report["portalExportAvailable"], false);
    assert_eq!(report["issues"].as_array().unwrap().len(), 1);
    assert!(preflight_has(&report, "unverified_gstn_schema"));
    let preview: Value = serde_json::from_str(report["previewJson"].as_str().unwrap()).unwrap();
    assert_eq!(preview["fp"], "092026");
    assert_eq!(preview["version"], "GST3.2.2");
    assert_eq!(preview["b2b"][0]["inv"][0]["idt"], "01-09-2026");
    assert_eq!(preview["b2b"][0]["inv"][0]["val"].to_string(), "47.20");
    assert_eq!(preview["b2cs"][0]["sply_ty"], "INTRA");
    assert_eq!(preview["b2cs"][0]["txval"].to_string(), "79.29");
    assert_eq!(preview["hsn"]["hsn_b2b"][0]["qty"].to_string(), "1.000");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["qty"].to_string(), "2.000");
    let table_13 = &preview["doc_issue"];
    assert!(table_13.get("doc_det_new").is_none());
    assert_eq!(table_13["doc_det"][0]["doc_num"], 1);
    let documents = &table_13["doc_det"][0]["docs"];
    assert_eq!(documents[0]["from"], "BUS/000001");
    assert_eq!(documents[1]["from"], "SALE/000001");
    assert_eq!(documents[1]["to"], "SALE/000002");
    assert_eq!(documents[1]["net_issue"], 2);
    let next_month = month.checked_add_months(chrono::Months::new(1)).unwrap();
    let empty = preflight(&store, next_month, turnover);
    assert!(empty["previewJson"].is_null());
    assert!(preflight_has(&empty, "preview_empty_period"));
}

#[test]
fn gstr1_preview_uses_the_selected_month_and_its_table_12_layout() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2025-04-01", "2025-04-01");
    let consumer = sale.customer_id;
    let registered = store
        .create_customer(CustomerInput {
            name: "Business buyer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "Address".into(),
        })
        .unwrap();
    store
        .set_product_filing_codes(sale.lines[0].product_id, "0101", "NOS")
        .unwrap();
    sale.lines[0].quantity_milli = 1_000;
    let april = sale.invoice_date;
    let may = april.checked_add_months(chrono::Months::new(1)).unwrap();
    for (date, customer) in [
        (april, consumer),
        (april, registered),
        (may, consumer),
        (may, registered),
    ] {
        sale.invoice_date = date;
        sale.customer_id = customer;
        sale.request_id = Uuid::new_v4();
        store.post_sale(copy(&sale)).unwrap();
    }
    let turnover = Some(5_000_000_000);
    let export = |month| -> Value {
        let report = preflight(&store, month, turnover);
        assert_eq!(report["documentsReviewed"], 2);
        serde_json::from_str(report["previewJson"].as_str().unwrap()).unwrap()
    };
    let combined = export(april);
    assert_eq!(combined["fp"], "042025");
    assert_eq!(combined["hsn"]["data"][0]["qty"].to_string(), "2.000");
    assert_eq!(combined["hsn"]["data"][0]["txval"].to_string(), "80.00");
    assert!(combined["hsn"].get("hsn_b2b").is_none());
    let split = export(may);
    assert_eq!(split["fp"], "052025");
    assert_eq!(split["hsn"]["hsn_b2b"][0]["qty"].to_string(), "1.000");
    assert_eq!(split["hsn"]["hsn_b2c"][0]["txval"].to_string(), "40.00");
    assert!(split["hsn"].get("data").is_none());
    assert_eq!(split["b2b"][0]["inv"][0]["idt"], "01-05-2025");
    assert_eq!(split["doc_issue"]["doc_det"][0]["docs"][0]["totnum"], 2);
}

#[test]
fn gstr1_preview_uses_the_original_invoice_threshold_for_consumer_credits() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) =
        dated_fixture_with_product(&mut store, "2024-04-01", "2024-07-01", |store, date| {
            store
                .create_product(ProductInput {
                    name: "Equipment".into(),
                    barcode: None,
                    sale_price_paise: 15_000_000,
                    gst_bps: 1_800,
                    opening_date: date,
                    opening_milli: 2_000,
                    opening_unit_cost_paise: 1200,
                })
                .unwrap()
        });
    store
        .set_product_filing_codes(sale.lines[0].product_id, "0101", "NOS")
        .unwrap();
    sale.place_of_supply = "29".into();
    sale.lines[0].quantity_milli = 1_000;
    let july = sale.invoice_date;
    let august = july.checked_add_months(chrono::Months::new(1)).unwrap();
    let invoice = store.post_sale(copy(&sale)).unwrap();
    let series = store.create_credit_note_series(august, "CN").unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            august,
            CreditAdjustment::PriceCorrection { net_paise: 1_000 },
            gst_credit(),
        ))
        .unwrap();
    let turnover = Some(5_000_000_000);
    let july_report = preflight(&store, july, turnover);
    let july_preview: Value =
        serde_json::from_str(july_report["previewJson"].as_str().unwrap()).unwrap();
    assert_eq!(july_preview["b2cs"][0]["txval"].to_string(), "150000.00");
    let august_report = preflight(&store, august, turnover);
    let august_preview: Value =
        serde_json::from_str(august_report["previewJson"].as_str().unwrap()).unwrap();
    assert_eq!(august_preview["b2cs"][0]["txval"].to_string(), "-10.00");
    assert!(august_preview.get("cdnur").is_none());
    sale.request_id = Uuid::new_v4();
    sale.invoice_date = august;
    store.post_sale(sale).unwrap();
    let august_report = preflight(&store, august, turnover);
    let august_preview: Value =
        serde_json::from_str(august_report["previewJson"].as_str().unwrap()).unwrap();
    assert_eq!(august_preview["b2cl"][0]["pos"], "29");
    assert_eq!(august_preview["b2cl"][0]["inv"][0]["idt"], "01-08-2024");
    assert_eq!(august_preview["b2cs"][0]["txval"].to_string(), "-10.00");
    assert_eq!(
        august_preview["hsn"]["data"][0]["txval"].to_string(),
        "149990.00"
    );
}

#[test]
fn september_preview_reconciles_table_5_and_consumer_credit_notes_to_b2c_hsn() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-08-01");
    let month = sale
        .invoice_date
        .checked_add_months(chrono::Months::new(1))
        .unwrap();
    sale.place_of_supply = "29".into();
    let product = store
        .create_product(ProductInput {
            barcode: None,
            name: "Equipment".into(),
            sale_price_paise: 10_000_000,
            gst_bps: 1_800,
            opening_date: sale.invoice_date,
            opening_milli: 3_000,
            opening_unit_cost_paise: 20_000,
        })
        .unwrap();
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    sale.lines[0].product_id = product;
    sale.lines[0].quantity_milli = 1_000;
    let invoice = store.post_sale(copy(&sale)).unwrap();
    let series = store.create_credit_note_series(month, "CN").unwrap();
    store
        .post_sales_credit_note(credit_note(
            invoice.id,
            series,
            month,
            CreditAdjustment::PriceCorrection { net_paise: 500 },
            gst_credit(),
        ))
        .unwrap();
    let turnover = Some(5_000_000_000);
    let report = preflight(&store, month, turnover);
    let preview: Value = serde_json::from_str(report["previewJson"].as_str().unwrap()).unwrap();
    let note = &preview["cdnur"][0];
    assert_eq!(note["typ"], "B2CL");
    assert_eq!(note["nt_dt"], "01-09-2026");
    assert_eq!(note["pos"], "29");
    assert_eq!(note["val"].to_string(), "5.90");
    assert_eq!(note["itms"][0]["itm_det"]["iamt"].to_string(), "0.90");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["txval"].to_string(), "-5.00");
    assert_eq!(preview["doc_issue"]["doc_det"][0]["doc_num"], 5);
    assert!(preview.get("b2cs").is_none());
    assert!(preview.get("b2cl").is_none());

    sale.invoice_date = month;
    sale.request_id = Uuid::new_v4();
    let second_rate = store
        .create_product(ProductInput {
            barcode: None,
            name: "Attachment".into(),
            sale_price_paise: 100_000,
            gst_bps: 1_200,
            opening_date: month,
            opening_milli: 1_000,
            opening_unit_cost_paise: 5_000,
        })
        .unwrap();
    store
        .set_product_filing_codes(second_rate, "0101", "NOS")
        .unwrap();
    sale.lines.push(SaleLineInput {
        product_id: second_rate,
        quantity_milli: 1_000,
        discount_paise: 0,
        treatment: SupplyTreatment::Taxable,
    });
    let current_invoice = store.post_sale(copy(&sale)).unwrap();
    store
        .post_sales_credit_note(credit_note(
            current_invoice.id,
            series,
            month,
            CreditAdjustment::GoodsReturn {
                quantity_milli: 100,
            },
            gst_credit(),
        ))
        .unwrap();

    // At exactly the threshold, the invoice remains in small B2C even though it is interstate.
    sale.request_id = Uuid::new_v4();
    sale.lines.truncate(1);
    sale.lines[0].discount_paise = 1_525_424;
    assert_eq!(store.post_sale(sale).unwrap().total_paise, 10_000_000);

    let report = preflight(&store, month, turnover);
    let preview: Value = serde_json::from_str(report["previewJson"].as_str().unwrap()).unwrap();
    let group = &preview["b2cl"][0];
    assert_eq!(group["pos"], "29");
    assert_eq!(group["inv"].as_array().unwrap().len(), 1);
    let invoice = &group["inv"][0];
    assert_eq!(invoice["inum"], current_invoice.invoice_number);
    assert_eq!(invoice["idt"], "01-09-2026");
    assert_eq!(invoice["val"].to_string(), "119120.00");
    let items = invoice["itms"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["itm_det"]["rt"].to_string(), "12.00");
    assert_eq!(items[1]["itm_det"]["iamt"].to_string(), "18000.00");
    assert!(items[1]["itm_det"].get("samt").is_none());
    assert!(invoice.get("pos").is_none());
    assert_eq!(preview["cdnur"].as_array().unwrap().len(), 2);
    assert_eq!(
        preview["cdnur"][1]["itms"][0]["itm_det"]["txval"].to_string(),
        "10000.00"
    );
    assert_eq!(preview["b2cs"][0]["txval"].to_string(), "84745.76");
    assert_eq!(preview["b2cs"][0]["iamt"].to_string(), "15254.24");
    let hsn = &preview["hsn"]["hsn_b2c"];
    assert_eq!(hsn[0]["txval"].to_string(), "1000.00");
    assert_eq!(hsn[0]["iamt"].to_string(), "120.00");
    assert_eq!(hsn[1]["qty"].to_string(), "1.900");
    assert_eq!(hsn[1]["txval"].to_string(), "174740.76");
    assert_eq!(hsn[1]["iamt"].to_string(), "31453.34");
}

#[test]
fn september_preview_reports_registered_credit_and_nets_small_consumer_credit() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2026-04-01", "2026-09-01");
    let month = sale.invoice_date;
    store
        .set_product_filing_codes(sale.lines[0].product_id, "0101", "NOS")
        .unwrap();
    sale.lines[0].quantity_milli = 1_000;
    let consumer = store.post_sale(copy(&sale)).unwrap();
    sale.customer_id = store
        .create_customer(CustomerInput {
            name: "Business buyer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "Address".into(),
        })
        .unwrap();
    sale.request_id = Uuid::new_v4();
    let registered = store.post_sale(sale).unwrap();
    let series = store.create_credit_note_series(month, "CN").unwrap();
    let next_day = month.succ_opt().unwrap();
    for (id, treatment, credit) in [
        (
            registered.id,
            gst_credit(),
            CreditAdjustment::GoodsReturn {
                quantity_milli: 500,
            },
        ),
        (
            consumer.id,
            CreditTaxTreatment::Commercial,
            CreditAdjustment::PriceCorrection { net_paise: 300 },
        ),
        (
            consumer.id,
            gst_credit(),
            CreditAdjustment::PriceCorrection { net_paise: 1_000 },
        ),
    ] {
        store
            .post_sales_credit_note(credit_note(id, series, next_day, credit, treatment))
            .unwrap();
    }
    let report = preflight(&store, month, Some(5_000_000_000));
    let preview: Value = serde_json::from_str(report["previewJson"].as_str().unwrap()).unwrap();
    let registered_note = &preview["cdnr"][0]["nt"][0];
    assert_eq!(preview["cdnr"][0]["ctin"], "27AAPFU0939F2ZU");
    assert_eq!(registered_note["nt_num"], "CN/000001");
    assert_eq!(registered_note["nt_dt"], "02-09-2026");
    assert_eq!(registered_note["ntty"], "C");
    assert_eq!(registered_note["val"].to_string(), "23.60");
    assert_eq!(
        registered_note["itms"][0]["itm_det"]["rt"].to_string(),
        "18.00"
    );
    assert_eq!(
        registered_note["itms"][0]["itm_det"]["camt"].to_string(),
        "1.80"
    );
    assert!(registered_note.get("inum").is_none());
    assert_eq!(preview["b2cs"][0]["txval"].to_string(), "30.00");
    assert_eq!(preview["hsn"]["hsn_b2b"][0]["qty"].to_string(), "0.500");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["qty"].to_string(), "1.000");
    assert_eq!(preview["hsn"]["hsn_b2c"][0]["txval"].to_string(), "30.00");
    assert_eq!(report["excludedFromFiling"]["netPaise"], -300);
    let docs = &preview["doc_issue"]["doc_det"][1];
    assert_eq!(docs["doc_num"], 5);
    assert_eq!(docs["docs"][0]["from"], "CN/000001");
    assert_eq!(docs["docs"][1]["from"], "CN/000003");
    assert!(preview.get("cdnur").is_none());
}

#[test]
fn filing_preflight_splits_modern_hsn_groups_and_reconciles_gst_and_commercial_credits() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (owner, mut sale) = dated_fixture(&mut store, "2025-04-01", "2025-05-01");
    let date = sale.invoice_date;
    store
        .set_product_filing_codes(sale.lines[0].product_id, "0101", "NOS")
        .unwrap();
    sale.lines[0].quantity_milli = 1_000;
    let consumer = store.post_sale(copy(&sale)).unwrap();
    let registered = store
        .create_customer(CustomerInput {
            name: "Business buyer".into(),
            state_code: "27".into(),
            gstin: Some("27AAPFU0939F2ZU".into()),
            billing_address: "Address".into(),
        })
        .unwrap();
    sale.request_id = Uuid::new_v4();
    sale.customer_id = registered;
    store.post_sale(sale).unwrap();
    let series = store.create_credit_note_series(date, "CN").unwrap();
    store
        .post_sales_credit_note(credit_note(
            consumer.id,
            series,
            date,
            CreditAdjustment::PriceCorrection { net_paise: 500 },
            gst_credit(),
        ))
        .unwrap();
    store
        .post_sales_credit_note(credit_note(
            consumer.id,
            series,
            date,
            CreditAdjustment::PriceCorrection { net_paise: 200 },
            CreditTaxTreatment::Commercial,
        ))
        .unwrap();
    let auditor = store.grant_auditor("Auditor", "678901").unwrap();
    store
        .sign_in(
            Uuid::parse_str(&owner.company_id).unwrap(),
            Uuid::parse_str(&auditor.user_id).unwrap(),
            "678901",
        )
        .unwrap();
    let report = preflight(&store, date, Some(5_000_000_000));
    assert_eq!(report["documentsReviewed"], 4);
    assert_eq!(report["minimumHsnDigits"], 4);
    assert_eq!(report["splitB2bB2c"], true);
    assert_eq!(report["portalExportAvailable"], false);
    assert_eq!(report["issues"].as_array().unwrap().len(), 1);
    assert!(preflight_has(&report, "unverified_gstn_schema"));
    assert_eq!(report["books"], report["journal"]);
    assert_eq!(report["books"]["netPaise"], 7_300);
    assert_eq!(report["books"]["cgstPaise"], 675);
    assert_eq!(report["difference"]["netPaise"], 0);
    assert_eq!(report["filingCandidates"]["netPaise"], 7_500);
    assert_eq!(report["excludedFromFiling"]["netPaise"], -200);
    let rows = report["hsnPreview"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["recipientGroup"], "b2b");
    assert_eq!(rows[0]["amounts"]["netPaise"], 4_000);
    assert_eq!(rows[1]["recipientGroup"], "b2c");
    assert_eq!(rows[1]["quantityMilli"], 1_000);
    assert_eq!(rows[1]["amounts"]["netPaise"], 3_500);
    let high_turnover = preflight(&store, date, Some(5_000_000_001));
    assert_eq!(high_turnover["minimumHsnDigits"], 6);
    assert!(preflight_has(&high_turnover, "short_hsn_sac"));
}

#[test]
fn filing_preflight_flags_data_defects_and_preserves_historic_invoice_snapshot() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let product = sale.lines[0].product_id;
    let invoice = store.post_sale(sale).unwrap();
    let original = store.sales_invoice(invoice.id).unwrap();
    let before = preflight(&store, invoice.invoice_date, None);
    assert!(preflight_has(&before, "historical_hsn_profile_unverified"));
    assert!(before["previewJson"].is_null());
    assert!(preflight_has(&before, "missing_hsn_sac"));
    assert!(preflight_has(&before, "missing_uqc"));
    assert!(store
        .set_product_filing_codes(product, "30559", "NOS")
        .is_err());
    assert!(store
        .set_product_filing_codes(product, "0101", "ZZZ")
        .is_err());
    store
        .record_invoice_line_filing_codes(invoice.id, 1, "0101", "NOS", "Original sales paperwork")
        .unwrap();
    assert_eq!(store.sales_invoice(invoice.id).unwrap(), original);
    let repaired = preflight(&store, invoice.invoice_date, None);
    assert!(!preflight_has(&repaired, "missing_hsn_sac"));
    assert!(!preflight_has(&repaired, "missing_uqc"));
    assert_eq!(repaired["hsnPreview"][0]["recipientGroup"], "combined");
    let period = store.create_filing_period(invoice.invoice_date).unwrap();
    store
        .db
        .execute(
            "UPDATE filing_periods SET gstr1_exported_at=?1 WHERE id=?2",
            params![now(), period.id],
        )
        .unwrap();
    store.mark_period_filed(invoice.invoice_date).unwrap();
    assert!(store
        .record_invoice_line_filing_codes(invoice.id, 1, "01011010", "NOS", "Another code")
        .is_err());

    // Inject inconsistencies directly to verify the read-only checklist detects them.
    store
        .db
        .execute(
            "UPDATE sales_invoices SET snapshot_json=json_set(snapshot_json,
        '$.invoiceDate','2017-08-01','$.supplierGstin',NULL,'$.customer.gstin','invalid',
        '$.lines[0].netPaise',9999,'$.lines[0].quantityMilli',-1) WHERE id=?1",
            [invoice.id.to_string()],
        )
        .unwrap();
    store.db.execute("UPDATE journal_lines SET credit_paise=901 WHERE source_id=?1 AND account_code='output_cgst'",
        [invoice.id.to_string()]).unwrap();
    let flagged = preflight(&store, invoice.invoice_date, None);
    for code in [
        "document_date_mismatch",
        "missing_supplier_gstin",
        "invalid_recipient_gstin",
        "document_totals_mismatch",
        "invalid_quantity",
        "document_journal_mismatch",
    ] {
        assert!(preflight_has(&flagged, code), "{code}: {flagged}");
    }
    assert_eq!(flagged["difference"]["cgstPaise"], -1);
    let difference = flagged["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == "document_journal_mismatch")
        .unwrap();
    assert_eq!(difference["documentNumber"], invoice.invoice_number);
}

#[test]
fn filing_preflight_blocks_composition_and_preserves_books_totals() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = dated_fixture(&mut store, "2025-04-01", "2025-05-01");
    let date = sale.invoice_date;
    store
        .db
        .execute(
            "UPDATE taxpayer_registrations SET taxpayer_type='composition'",
            [],
        )
        .unwrap();
    store.post_sale(sale).unwrap();
    let report = preflight(&store, date, Some(0));
    assert!(preflight_has(&report, "gstr1_registration_required"));
    assert_eq!(report["filingCandidates"]["netPaise"], 0);
    assert_eq!(report["excludedFromFiling"]["netPaise"], 10_000);
    assert_eq!(report["books"], report["journal"]);
}

#[test]
fn desktop_workspace_reads_posted_company_activity_and_balances() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let previous = sale.invoice_date;
    let customer = sale.customer_id;
    let invoice = store.post_sale(sale).unwrap();
    let receipt = payment(
        PaymentDirection::CustomerReceipt,
        customer,
        invoice.id,
        2,
        PaymentMode::Bank,
        4_000,
    );
    let through = receipt.payment_date;
    store.post_payment(receipt).unwrap();
    let activity = json!(store.workspace_period(previous, through).unwrap());
    assert_eq!(activity["salesPaise"], 10_000);
    assert_eq!(activity["receivablePaise"], 7_800);
    assert_eq!(activity["rows"][0]["kind"], "payment");
    assert_eq!(activity["rows"][1]["reference"], invoice.invoice_number);
    let workspace = json!(store.workspace().unwrap());
    assert_eq!(workspace["products"][0]["quantityMilli"], 1_500);
    assert_eq!(workspace["series"][0]["prefix"], "SALE");
    store.sign_out();
    assert!(matches!(store.workspace(), Err(Error::SignedOut)));
}

#[test]
fn invoice_split_posts_both_receipts_atomically_and_can_be_retried() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let cash = Uuid::new_v4();
    let bank = Uuid::new_v4();
    let payment = |bank_amount| {
        serde_json::from_value(json!({
            "cashRequestId":cash,"bankRequestId":bank,"cashPaise":4000,"bankPaise":bank_amount
        }))
        .unwrap()
    };

    assert!(store
        .post_sale_with_payment(copy(&sale), Some(payment(9000)))
        .is_err());
    assert_eq!(balance(&store), (4000, 4800));
    assert!(store.payment(cash).is_err());
    assert!(store.sales_invoice(sale.request_id).is_err());

    let invoice = store
        .post_sale_with_payment(copy(&sale), Some(payment(7800)))
        .unwrap();
    assert_eq!(invoice.total_paise, 11800);
    let saved = store.sales_invoice(invoice.id).unwrap();
    assert_eq!(saved["payment"], json!({"cashPaise":4000,"bankPaise":7800}));
    assert!(store.payment(cash).is_ok());
    assert!(store.payment(bank).is_ok());
    assert_eq!(
        store
            .post_sale_with_payment(copy(&sale), Some(payment(7800)))
            .unwrap()
            .id,
        invoice.id
    );
    assert!(store
        .post_sale_with_payment(copy(&sale), Some(payment(1)))
        .is_err());
    assert_eq!(balance(&store), (1500, 1800));
}

#[test]
fn party_edits_keep_invoice_snapshots_and_failed_import_leaves_no_rows() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let invoice = store.post_sale(copy(&sale)).unwrap();
    let details = |name, phone| {
        serde_json::from_value(json!({
            "name":name,"phone":phone,"stateCode":"27","gstin":null,"billingAddress":"Local address"
        }))
        .unwrap()
    };

    assert!(store
        .import_customers(vec![
            details("Will roll back", "9876543210"),
            details("Invalid", "123")
        ])
        .is_err());
    let workspace = json!(store.workspace().unwrap());
    assert_eq!(workspace["parties"].as_array().unwrap().len(), 1);
    store
        .save_party_details(
            "customer",
            Some(sale.customer_id),
            details("Updated", "9876543210"),
        )
        .unwrap();
    let workspace = json!(store.workspace().unwrap());
    assert_eq!(workspace["parties"][0]["phone"], "9876543210");
    assert_eq!(workspace["parties"][0]["name"], "Updated");
    assert_eq!(
        store.sales_invoice(invoice.id).unwrap()["customer"]["name"],
        "Customer"
    );
}

fn draft_form(date: NaiveDate) -> crate::storage::transaction_drafts::DraftData {
    serde_json::from_value(json!({
        "partyId":"","saleType":"b2c","customerName":"Unfinished customer","customerPhone":"",
        "customerGstin":"","customerState":"27","customerAddress":"","supplierName":"",
        "paymentMode":"credit","cash":"","bank":"","partySearch":"","date":date.to_string(),
        "pos":"27","seriesId":"","reference":"","rcm":false,"locationId":"",
        "lines":[{"key":"line-1","productId":"","search":"","quantity":"","price":"","rate":"",
            "discount":"0","treatment":"taxable","itcStatus":"eligible"}],
        "replacementReference":null,"cashRequestId":Uuid::new_v4(),"bankRequestId":Uuid::new_v4()
    }))
    .unwrap()
}

#[test]
fn correction_reviews_and_rolls_back_a_failed_sale_replacement() {
    use crate::storage::transaction_drafts::DraftKind;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    let original = store.post_sale(copy(&sale)).unwrap();
    let initial_stock = balance(&store);
    sale.request_id = Uuid::new_v4();
    sale.lines[0].quantity_milli = 3_000;
    let correction = |token: Option<&str>| {
        serde_json::from_value(json!({
            "originalId":original.id,"reviewToken":token
        }))
        .unwrap()
    };
    store
        .save_transaction_draft(
            DraftKind::Sale,
            sale.request_id,
            None,
            "Customer",
            draft_form(sale.invoice_date),
        )
        .unwrap();
    let preview = json!(store
        .correct_sale(copy(&sale), None, Some(1), correction(None))
        .unwrap());
    assert_eq!(preview["posted"], false);
    assert_eq!(preview["replacement"]["lines"][0]["quantityMilli"], 3_000);
    assert!(store.sales_invoice(original.id).unwrap()["cancellation"].is_null());
    assert!(store.sales_invoice(sale.request_id).is_err());
    assert_eq!(initial_stock, balance(&store));
    let token = preview["reviewToken"].as_str().unwrap();
    assert!(store
        .correct_sale(copy(&sale), None, Some(1), correction(Some("stale")))
        .is_err());
    store
        .db
        .execute_batch(
            "CREATE TRIGGER test_fail_correction BEFORE INSERT ON document_corrections
        BEGIN SELECT RAISE(ABORT,'test failure after replacement posted'); END;",
        )
        .unwrap();
    assert!(store
        .correct_sale(copy(&sale), None, Some(1), correction(Some(token)))
        .is_err());
    assert!(store.sales_invoice(original.id).unwrap()["cancellation"].is_null());
    assert!(store.sales_invoice(sale.request_id).is_err());
    assert!(store.transaction_draft(sale.request_id).is_ok());
    assert_eq!(initial_stock, balance(&store));
    store
        .db
        .execute_batch("DROP TRIGGER test_fail_correction")
        .unwrap();
    let result = json!(store
        .correct_sale(copy(&sale), None, Some(1), correction(Some(token)))
        .unwrap());
    assert_eq!(result["posted"], true);
    assert_eq!(
        store.sales_invoice(original.id).unwrap()["replacedBy"]["id"],
        json!(sale.request_id)
    );
    assert_eq!(
        store.sales_invoice(sale.request_id).unwrap()["replaces"]["id"],
        json!(original.id)
    );
    assert!(store.transaction_draft(sale.request_id).is_err());
    assert_eq!(balance(&store).0, 1_000);
    assert_eq!(
        result,
        json!(store
            .correct_sale(copy(&sale), None, Some(1), correction(Some(token)))
            .unwrap())
    );
}

#[test]
fn quotation_revisions_leave_books_unchanged_and_conversion_keeps_the_quoted_price() {
    use super::quotations::QuoteStatus;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let fiscal_year = if today.month() >= 4 {
        today.year()
    } else {
        today.year() - 1
    };
    let fiscal_start = NaiveDate::from_ymd_opt(fiscal_year, 4, 1).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, &fiscal_start.to_string(), &today.to_string());
    let initial_stock = balance(&store);
    let journal_count = |store: &Store| {
        store
            .db
            .query_row("SELECT count(*) FROM journal_lines", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
    };
    let before = journal_count(&store);
    let quoted = |price| {
        serde_json::from_value(json!({
        "customerId":sale.customer_id,"placeOfSupply":sale.place_of_supply,"localTax":"sgst",
        "validUntil":today + chrono::Days::new(7),"terms":"Demo payment terms",
        "lines":[{"productId":sale.lines[0].product_id,"quantityMilli":2500,"unitPricePaise":price,
                  "discountPaise":100,"treatment":"taxable"}]
    })).unwrap()
    };
    let quote = json!(store.save_quotation(None, None, quoted(4500)).unwrap());
    assert_eq!(quote["reference"], "QT/000001");
    let id = quote["id"].as_str().unwrap().parse().unwrap();
    let revised = json!(store
        .save_quotation(Some(id), Some(1), quoted(5000))
        .unwrap());
    assert_eq!(revised["revision"], 2);
    assert!(store
        .save_quotation(Some(id), Some(1), quoted(6000))
        .is_err());
    store.set_quote_status(id, 2, QuoteStatus::Sent).unwrap();
    store
        .set_quote_status(id, 3, QuoteStatus::Accepted)
        .unwrap();
    assert_eq!(store.quotation_history(id).unwrap().len(), 4);
    store.set_quotation_follow_up(id, 4, Some(today)).unwrap();
    assert_eq!(store.due_quotation_follow_ups().unwrap(), 1);
    assert!(store.set_quotation_follow_up(id, 4, None).is_err());
    assert_eq!(
        json!(store.quotations().unwrap())[0]["followUpOn"],
        json!(today)
    );
    assert_eq!(initial_stock, balance(&store));
    assert_eq!(before, journal_count(&store));
    sale.lines[0].discount_paise = 100;
    let mut mismatch = copy(&sale);
    mismatch.lines[0].quantity_milli = 3000;
    assert!(store
        .invoice_from_quotation(id, mismatch, None, None)
        .is_err());
    store
        .db
        .execute(
            "UPDATE products SET sale_price_paise=6000 WHERE id=?1",
            [sale.lines[0].product_id.to_string()],
        )
        .unwrap();
    let invoice = store
        .invoice_from_quotation(id, copy(&sale), None, None)
        .unwrap();
    assert_eq!(json!(invoice.total_paise), revised["totalPaise"]);
    assert_eq!(
        store.sales_invoice(invoice.id).unwrap()["lines"][0]["unitPricePaise"],
        5000
    );
    assert_eq!(
        store.sales_invoice(invoice.id).unwrap()["quotationReference"],
        "QT/000001"
    );
    assert_eq!(balance(&store).0, initial_stock.0 - 2500);
    assert_eq!(
        store
            .invoice_from_quotation(id, copy(&sale), None, None)
            .unwrap()
            .id,
        invoice.id
    );
    sale.request_id = Uuid::new_v4();
    assert!(store.invoice_from_quotation(id, sale, None, None).is_err());
    assert_eq!(store.quotation_history(id).unwrap().len(), 6);
    assert_eq!(store.due_quotation_follow_ups().unwrap(), 0);
}

#[test]
fn warehouse_sales_orders_protect_release_and_atomically_consume_reservations() {
    use super::quotations::QuoteStatus;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let year = if today.month() >= 4 {
        today.year()
    } else {
        today.year() - 1
    };
    let start = NaiveDate::from_ymd_opt(year, 4, 1).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, &start.to_string(), &today.to_string());
    let product = sale.lines[0].product_id;
    let warehouse = store.add_stock_location("Dispatch").unwrap();
    let transfer = |from: Option<Uuid>, to: Option<Uuid>, quantity| {
        serde_json::from_value(json!({
            "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":from,"toLocationId":to,
            "date":today,"quantityMilli":quantity,"reason":"Warehouse test"
        }))
        .unwrap()
    };
    store
        .post_stock_transfer(transfer(None, Some(warehouse), 3000))
        .unwrap();
    sale.location_id = Some(warehouse);
    sale.lines[0].quantity_milli = 1200;
    sale.lines
        .push(serde_json::from_value(json!(sale.lines[0])).unwrap());
    let quote_line = json!({"productId":product,"quantityMilli":1200,"unitPricePaise":3900,
        "discountPaise":0,"treatment":"taxable"});
    let quote_input = || {
        serde_json::from_value(json!({
            "customerId":sale.customer_id,"placeOfSupply":sale.place_of_supply,"localTax":"sgst",
            "validUntil":today + chrono::Days::new(4),"terms":"","lines":[quote_line,quote_line]
        }))
        .unwrap()
    };
    let quote = json!(store.save_quotation(None, None, quote_input()).unwrap());
    let quote_id = quote["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    store
        .set_quote_status(quote_id, 1, QuoteStatus::Sent)
        .unwrap();
    store
        .set_quote_status(quote_id, 2, QuoteStatus::Accepted)
        .unwrap();
    let order_input = |id, location: Option<Uuid>| {
        serde_json::from_value(json!({
        "id":id,"quotationId":quote_id,"locationId":location,"expiresOn":today + chrono::Days::new(2)
    })).unwrap()
    };
    let counts = |store: &Store, location: Option<Uuid>| {
        let rows = json!(store.stock_levels(product).unwrap());
        let row = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["locationId"] == json!(location))
            .unwrap();
        (
            row["quantityMilli"].as_i64().unwrap(),
            row["reservedMilli"].as_i64().unwrap(),
            row["availableMilli"].as_i64().unwrap(),
        )
    };
    let journal = |store: &Store| {
        store
            .db
            .query_row("SELECT count(*) FROM journal_lines", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
    };
    let before = journal(&store);
    assert!(store
        .confirm_sales_order(order_input(Uuid::new_v4(), None))
        .is_err());
    let first = Uuid::new_v4();
    store
        .confirm_sales_order(order_input(first, Some(warehouse)))
        .unwrap();
    store
        .confirm_sales_order(order_input(first, Some(warehouse)))
        .unwrap();
    assert_eq!(
        json!(store.quotations().unwrap())[0]["activeSalesOrderId"],
        json!(first)
    );
    assert_eq!(counts(&store, Some(warehouse)), (3000, 2400, 600));
    assert_eq!(counts(&store, None), (1000, 0, 1000));
    assert!(store
        .post_sale(copy(&sale))
        .unwrap_err()
        .to_string()
        .contains("reserved"));
    assert!(store
        .invoice_from_quotation(quote_id, copy(&sale), None, None)
        .is_err());
    assert!(store
        .post_stock_transfer(transfer(Some(warehouse), None, 700))
        .is_err());
    assert!(store
        .record_stock_count(
            stock::StockCountInput {
                request_id: Uuid::new_v4(),
                product_id: product,
                location_id: Some(warehouse),
                date: today,
                counted_milli: 2000,
                unit_cost_paise: None,
                reason: "Stock count test".into(),
            },
            None
        )
        .is_err());
    assert_eq!(journal(&store), before);
    store.cancel_sales_order(first).unwrap();
    assert_eq!(counts(&store, Some(warehouse)), (3000, 0, 3000));

    let second = Uuid::new_v4();
    store
        .confirm_sales_order(order_input(second, Some(warehouse)))
        .unwrap();
    let yesterday = today.pred_opt().unwrap().to_string();
    store
        .db
        .execute(
            "UPDATE sales_orders SET confirmed_on=?1,expires_on=?1 WHERE id=?2",
            params![yesterday, second.to_string()],
        )
        .unwrap();
    assert_eq!(counts(&store, Some(warehouse)), (3000, 0, 3000));
    assert_eq!(json!(store.sales_orders().unwrap())[0]["status"], "expired");
    assert!(store
        .invoice_from_sales_order(second, copy(&sale), None, None)
        .is_err());

    let third = Uuid::new_v4();
    store
        .confirm_sales_order(order_input(third, Some(warehouse)))
        .unwrap();
    let mut incorrect_location = copy(&sale);
    incorrect_location.location_id = None;
    assert!(store
        .invoice_from_sales_order(third, incorrect_location, None, None)
        .is_err());
    store
        .db
        .execute_batch(
            "CREATE TRIGGER test_fail_order_invoice BEFORE INSERT ON sales_invoices
        BEGIN SELECT RAISE(ABORT,'test failure after stock issue'); END;",
        )
        .unwrap();
    assert!(store
        .invoice_from_sales_order(third, copy(&sale), None, None)
        .is_err());
    assert_eq!(counts(&store, Some(warehouse)), (3000, 2400, 600));
    assert_eq!(journal(&store), before);
    store
        .db
        .execute_batch("DROP TRIGGER test_fail_order_invoice")
        .unwrap();
    let invoice = store
        .invoice_from_sales_order(third, copy(&sale), None, None)
        .unwrap();
    assert_eq!(counts(&store, Some(warehouse)), (600, 0, 600));
    assert_eq!(invoice.net_paise, 9360);
    assert_eq!(
        store.sales_invoice(invoice.id).unwrap()["salesOrderReference"],
        "SO/000003"
    );
    assert_eq!(
        json!(store.sales_orders().unwrap())[0]["status"],
        "fulfilled"
    );
    assert_eq!(
        store
            .invoice_from_sales_order(third, sale, None, None)
            .unwrap()
            .id,
        invoice.id
    );
}

#[test]
fn warehouse_reorder_uses_net_local_sales_reserved_stock_and_supplier_lead_time() {
    use super::quotations::QuoteStatus;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let today = quotations::quotation_today();
    let year = if today.month() >= 4 {
        today.year()
    } else {
        today.year() - 1
    };
    let fiscal_start = NaiveDate::from_ymd_opt(year, 4, 1).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, &fiscal_start.to_string(), &today.to_string());
    let product = sale.lines[0].product_id;
    store
        .set_product_filing_codes(product, "0101", "NOS")
        .unwrap();
    let warehouse = store.add_stock_location("Dispatch").unwrap();
    let supplier_id = supplier(&mut store, true);
    store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":null,"toLocationId":warehouse,
        "date":today,"quantityMilli":3000,"reason":"Warehouse test"
    })).unwrap()).unwrap();
    let mut purchase = bill(supplier_id, product);
    purchase.bill_date = today;
    purchase.location_id = Some(warehouse);
    purchase.lines[0].quantity_milli = 1000;
    store.post_purchase(purchase).unwrap();

    sale.lines[0].quantity_milli = 1000;
    let voided = store.post_sale(copy(&sale)).unwrap();
    store
        .cancel_sales_invoice(cancellation_input(voided.id, today), false)
        .unwrap();
    sale.request_id = Uuid::new_v4();
    sale.location_id = Some(warehouse);
    store.post_sale(copy(&sale)).unwrap();

    let quote=json!(store.save_quotation(None,None,serde_json::from_value(json!({
        "customerId":sale.customer_id,"placeOfSupply":"27","localTax":"sgst","validUntil":today,"terms":"",
        "lines":[{"productId":product,"quantityMilli":2000,"unitPricePaise":4000,"discountPaise":0,"treatment":"taxable"}]
    })).unwrap()).unwrap());
    let id = quote["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    store.set_quote_status(id, 1, QuoteStatus::Sent).unwrap();
    store
        .set_quote_status(id, 2, QuoteStatus::Accepted)
        .unwrap();
    store
        .confirm_sales_order(
            serde_json::from_value(json!({
                "id":Uuid::new_v4(),"quotationId":id,"locationId":warehouse,"expiresOn":today
            }))
            .unwrap(),
        )
        .unwrap();

    let dispatch = |store: &Store| {
        json!(store
            .reorder_plan(Some(product), Some(warehouse.to_string()))
            .unwrap())["rows"][0]
            .clone()
    };
    let row = dispatch(&store);
    assert_eq!(row["onHandMilli"], 3000);
    assert_eq!(row["reservedMilli"], 2000);
    assert_eq!(row["availableMilli"], 1000);
    assert_eq!(row["netSalesMilli"], 1000);
    assert_eq!(row["supplierId"], json!(supplier_id));
    assert_eq!(row["supplierSuggested"], true);
    assert!(row["leadDays"].is_null());

    let activity = json!(store
        .stock_activity_report(Some(product), Some(warehouse.to_string()), None)
        .unwrap());
    let row = &activity["rows"][0];
    assert_eq!(row["onHandMilli"], 3000);
    assert_eq!(row["availableMilli"], 1000);
    assert_eq!(row["coverageDays"], 90);
    assert_eq!(row["lastPurchase"], json!(today));
    assert_eq!(row["lastSale"], json!(today));
    assert_eq!(row["movementClass"], "slow");
    let main = json!(store
        .stock_activity_report(Some(product), Some(String::new()), None)
        .unwrap());
    assert!(main["rows"][0]["lastSale"].is_null());
    assert_eq!(main["rows"][0]["netSalesMilli"], 0);

    let policy = |warehouse, minimum, supplier, lead| {
        serde_json::from_value(json!({
        "productId":product,"locationId":warehouse,"minimumMilli":minimum,"supplierId":supplier,"leadDays":lead
    })).unwrap()
    };
    assert!(store
        .set_reorder_policy(policy(Some(warehouse), Some(1500), None, Some(14)))
        .is_err());
    store
        .set_reorder_policy(policy(
            Some(warehouse),
            Some(1500),
            Some(supplier_id),
            Some(14),
        ))
        .unwrap();
    let row = dispatch(&store);
    assert_eq!(row["stockStatus"], "low_stock");
    assert_eq!(row["reorderPointMilli"], 1656);
    assert_eq!(row["suggestedMilli"], 1000);
    assert_eq!(row["orderOn"], json!(today));
    assert_eq!(row["expectedOn"], json!(today + chrono::Days::new(14)));
    let main = json!(store
        .reorder_plan(Some(product), Some(String::new()))
        .unwrap());
    assert_eq!(main["rows"][0]["netSalesMilli"], 0);
    assert_eq!(main["rows"][0]["reservedMilli"], 0);
    assert!(main["rows"][0]["supplierId"].is_null());
    store
        .set_reorder_policy(policy(
            Some(warehouse),
            Some(0),
            Some(supplier_id),
            Some(14),
        ))
        .unwrap();
    let future = dispatch(&store);
    assert_eq!(future["reorderPointMilli"], 156);
    assert_eq!(future["orderOn"], json!(today + chrono::Days::new(75)));
    assert_eq!(future["expectedOn"], json!(today + chrono::Days::new(89)));
    store
        .set_reorder_policy(policy(Some(warehouse), Some(1500), None, None))
        .unwrap();
    let top_up = dispatch(&store);
    assert_eq!(top_up["suggestedMilli"], 1000);
    assert!(top_up["expectedOn"].is_null());
    store
        .set_reorder_policy(policy(Some(warehouse), None, None, None))
        .unwrap();
    assert!(dispatch(&store)["minimumMilli"].is_null());
}

#[test]
fn stock_activity_flags_idle_warehouse_balances_and_classifies_selling_frequency() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2024-04-01", "2024-04-01");
    let product = sale.lines[0].product_id;
    let dispatch = store.add_stock_location("Dispatch").unwrap();
    let transfer_date = NaiveDate::from_ymd_opt(2024, 8, 1).unwrap();
    store.post_stock_transfer(serde_json::from_value(json!({
        "requestId":Uuid::new_v4(),"productId":product,"fromLocationId":null,"toLocationId":dispatch,
        "date":transfer_date,"quantityMilli":1000,"reason":"Warehouse test"
    })).unwrap()).unwrap();
    let as_of = NaiveDate::from_ymd_opt(2024, 12, 20).unwrap();
    sale.lines[0].quantity_milli = 100;
    for day in 1..=13 {
        sale.invoice_date = as_of - chrono::Days::new(14 - day);
        sale.request_id = Uuid::new_v4();
        store.post_sale(copy(&sale)).unwrap();
    }
    let report = |store: &Store, days| {
        json!(store
            .stock_activity_report_at(as_of, Some(product), None, days)
            .unwrap())
    };
    let at_default = report(&store, None);
    assert_eq!(at_default["inactivityDays"], 90);
    let rows = at_default["rows"].as_array().unwrap();
    let dispatch_row = rows
        .iter()
        .find(|row| row["locationId"] == json!(dispatch))
        .unwrap();
    assert_eq!(dispatch_row["lastMovement"], json!(transfer_date));
    assert!(dispatch_row["lastPurchase"].is_null());
    assert!(dispatch_row["lastSale"].is_null());
    assert!(dispatch_row["coverageDays"].is_null());
    assert_eq!(dispatch_row["deadStock"], true);
    assert_eq!(dispatch_row["onHandMilli"], 1000);
    assert_eq!(dispatch_row["stockValuePaise"], 1200);
    let main = rows.iter().find(|row| row["locationId"].is_null()).unwrap();
    assert_eq!(main["deadStock"], false);
    assert_eq!(main["movementClass"], "fast");
    assert_eq!(main["sellingDays"], 13);
    assert_eq!(main["monthlySalesMilli"], 433);
    assert_eq!(main["coverageDays"], 117);
    let dispatch_is_dead = |report: &Value| {
        report["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["locationId"] == json!(dispatch))
            .unwrap()["deadStock"]
            == true
    };
    assert!(!dispatch_is_dead(&report(&store, Some(142))));
    assert!(store.set_stock_inactivity_days(0).is_err());
    store.set_stock_inactivity_days(142).unwrap();
    assert_eq!(report(&store, None)["savedInactivityDays"], 142);
    assert!(!dispatch_is_dead(&report(&store, None)));
    store.set_stock_inactivity_days(1).unwrap();
    assert_eq!(store.dead_stock_alert_count().unwrap(), 2);
}

#[test]
fn corrected_purchase_reuses_the_supplier_reference_and_links_both_versions() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let product = sale.lines[0].product_id;
    let original = store.post_purchase(bill(supplier_id, product)).unwrap();
    let mut replacement = bill(supplier_id, product);
    replacement.lines[0].quantity_milli = 3_000;
    let input = |token: Option<&str>| {
        serde_json::from_value(json!({"originalId":original.id,"reviewToken":token})).unwrap()
    };
    let copy = || serde_json::from_value(json!(replacement)).unwrap();
    let preview = json!(store.correct_purchase(copy(), None, input(None)).unwrap());
    assert!(store.purchase_bill(original.id).unwrap()["cancellation"].is_null());
    assert_eq!(balance(&store).0, 6_000);
    let posted = json!(store
        .correct_purchase(copy(), None, input(preview["reviewToken"].as_str()))
        .unwrap());
    assert_eq!(
        posted["replacement"]["reference"],
        original.supplier_reference
    );
    assert_eq!(balance(&store).0, 7_000);
    assert_eq!(
        store.purchase_bill(original.id).unwrap()["replacedBy"]["id"],
        json!(replacement.request_id)
    );
    assert_eq!(
        store.purchase_bill(replacement.request_id).unwrap()["replaces"]["id"],
        json!(original.id)
    );
}

#[test]
fn bank_matches_are_audited_and_leave_the_journal_unchanged() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let month = sale.invoice_date;
    let invoice = store.post_sale(copy(&sale)).unwrap();
    store
        .post_payment(payment(
            PaymentDirection::CustomerReceipt,
            sale.customer_id,
            invoice.id,
            2,
            PaymentMode::Bank,
            1500,
        ))
        .unwrap();
    let import = || {
        serde_json::from_value(json!([
            {"date":"2017-07-02","description":"Transfer","reference":"BANK-01","amountPaise":1500},
            {"date":"2017-07-02","description":"Transfer","reference":"BANK-01","amountPaise":1500},
            {"date":"2017-07-02","description":"Fee","reference":"","amountPaise":-50}
        ]))
        .unwrap()
    };
    assert_eq!(store.import_bank_statement(month, import()).unwrap(), 3);
    assert_eq!(store.import_bank_statement(month, import()).unwrap(), 0);
    let baseline = json!(store.bank_reconciliation(month).unwrap());
    let id = |value: &Value| value.as_str().unwrap().parse::<Uuid>().unwrap();
    let book = id(&baseline["book"][0]["id"]);
    let rows = baseline["statement"].as_array().unwrap();
    let fee = rows.iter().find(|r| r["amountPaise"] == -50).unwrap();
    let duplicates = rows
        .iter()
        .filter(|r| r["amountPaise"] == 1500)
        .collect::<Vec<_>>();
    let first = id(&duplicates[0]["id"]);
    let second = id(&duplicates[1]["id"]);
    assert!(store.set_bank_match(id(&fee["id"]), Some(book)).is_err());
    store.set_bank_match(first, Some(book)).unwrap();
    store.set_bank_match(first, Some(book)).unwrap();
    assert!(store.set_bank_match(second, Some(book)).is_err());
    let matched = json!(store.bank_reconciliation(month).unwrap());
    assert_eq!(matched["book"][0]["matched"], true);
    assert_eq!(baseline["bookClosingPaise"], matched["bookClosingPaise"]);
    store.set_bank_match(first, None).unwrap();
    assert_eq!(json!(store.bank_reconciliation(month).unwrap()), baseline);
    assert_eq!(
        store
            .audit_events(30, 0)
            .unwrap()
            .iter()
            .filter(|row| row.entity_type == "bank_reconciliation")
            .count(),
        2
    );
}

#[test]
fn saved_drafts_reopen_and_only_posting_changes_the_books() {
    use crate::storage::transaction_drafts::DraftKind;
    let path = std::env::temp_dir().join(format!("ledgerlit-drafts-{}.sqlite3", Uuid::new_v4()));
    let mut store = Store::open(&path).unwrap();
    let (owner, mut sale) = fixture(&mut store);
    let date = sale.invoice_date;
    let supplier_id = supplier(&mut store, true);
    let purchase = bill(supplier_id, sale.lines[0].product_id);
    let sale_id = sale.request_id;
    let purchase_id = purchase.request_id;
    let initial_stock = balance(&store);
    let journal_count = |s: &Store| -> i64 {
        s.db.query_row("SELECT count(*) FROM journal_lines", [], |row| row.get(0))
            .unwrap()
    };
    let initial_journal = journal_count(&store);
    let filing_preview = |s: &Store| preflight(s, date, Some(0));
    let initial_filing = filing_preview(&store);

    assert_eq!(
        store
            .save_transaction_draft(
                DraftKind::Sale,
                sale_id,
                None,
                "Unfinished customer",
                draft_form(date)
            )
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .save_transaction_draft(DraftKind::Purchase, purchase_id, None, "", draft_form(date))
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .save_transaction_draft(
                DraftKind::Sale,
                sale_id,
                Some(1),
                "Customer edited",
                draft_form(date)
            )
            .unwrap(),
        2
    );
    assert!(store
        .discard_transaction_draft(DraftKind::Sale, sale_id, 1)
        .is_err());
    assert_eq!(balance(&store), initial_stock);
    assert_eq!(journal_count(&store), initial_journal);
    assert_eq!(filing_preview(&store), initial_filing);
    assert!(store.register(date, date).unwrap().is_empty());
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert!(store.transaction_drafts(DraftKind::Sale).is_err());
    store
        .sign_in(
            owner.company_id.parse().unwrap(),
            owner.user_id.parse().unwrap(),
            "example-password",
        )
        .unwrap();
    assert_eq!(
        json!(store.transaction_draft(sale_id).unwrap())["data"]["customerName"],
        "Unfinished customer"
    );
    assert_eq!(
        json!(store.transaction_drafts(DraftKind::Sale).unwrap())[0]["partyName"],
        "Customer edited"
    );
    assert_eq!(
        store.transaction_drafts(DraftKind::Purchase).unwrap().len(),
        1
    );
    assert!(store
        .post_sale_transaction(copy(&sale), None, Some(1))
        .is_err());

    let quantity = sale.lines[0].quantity_milli;
    sale.lines[0].quantity_milli = 99_000;
    assert!(store
        .post_sale_transaction(copy(&sale), None, Some(2))
        .is_err());
    assert!(store.transaction_draft(sale_id).is_ok());
    assert_eq!(balance(&store), initial_stock);
    assert_eq!(journal_count(&store), initial_journal);
    sale.lines[0].quantity_milli = quantity;

    let invoice = store
        .post_sale_transaction(copy(&sale), None, Some(2))
        .unwrap();
    assert!(store.transaction_draft(sale_id).is_err());
    assert_ne!(journal_count(&store), initial_journal);
    assert_ne!(filing_preview(&store), initial_filing);
    assert_eq!(
        store
            .post_sale_transaction(copy(&sale), None, Some(2))
            .unwrap()
            .id,
        invoice.id
    );
    let retry: PurchaseInput = serde_json::from_value(json!(purchase)).unwrap();
    let posted = store.post_purchase_transaction(purchase, Some(1)).unwrap();
    assert!(store.transaction_draft(purchase_id).is_err());
    assert_eq!(
        store.post_purchase_transaction(retry, Some(1)).unwrap().id,
        posted.id
    );
    assert_ne!(balance(&store), initial_stock);
    drop(store);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn product_minimum_is_optional_and_does_not_change_stock() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let initial_stock = balance(&store);
    let product = sale.lines[0].product_id;
    let details = |minimum| {
        serde_json::from_value(json!({
            "name":"Test item","salePricePaise":4000,"gstBps":1800,
            "minimumStock":{"quantityMilli":minimum}
        }))
        .unwrap()
    };

    assert!(json!(store.workspace().unwrap())["products"][0]["minimumStockMilli"].is_null());
    assert!(store
        .update_product_details(product, details(Some(-1)))
        .is_err());
    store
        .update_product_details(product, details(Some(4000)))
        .unwrap();
    assert_eq!(
        json!(store.workspace().unwrap())["products"][0]["minimumStockMilli"],
        4000
    );
    store
        .update_product_details(product, details(Some(0)))
        .unwrap();
    assert_eq!(
        json!(store.workspace().unwrap())["products"][0]["minimumStockMilli"],
        0
    );
    store
        .update_product_details(product, details(None))
        .unwrap();
    assert!(json!(store.workspace().unwrap())["products"][0]["minimumStockMilli"].is_null());
    assert_eq!(balance(&store), initial_stock);
}

#[test]
fn mixed_payment_allocates_across_invoices_and_produces_one_receipt() {
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = fixture(&mut store);
    sale.lines[0].quantity_milli = 1000;
    let first = store.post_sale(copy(&sale)).unwrap();
    sale.request_id = Uuid::new_v4();
    let second = store.post_sale(copy(&sale)).unwrap();
    let cash = Uuid::new_v4();
    let bank = Uuid::new_v4();
    let input = |first_amount, second_amount| {
        serde_json::from_value(json!({
        "cashRequestId":cash,"bankRequestId":bank,"direction":"customer_receipt","partyId":sale.customer_id,
        "paymentDate":sale.invoice_date,"cashPaise":2500,"bankPaise":4500,"reference":"Transfer and cash",
        "allocations":[{"documentId":first.id,"amountPaise":first_amount},{"documentId":second.id,"amountPaise":second_amount}]
    })).unwrap()
    };
    assert!(store.post_mixed_payment(input(4000, 3001)).is_err());
    assert!(store.post_mixed_payment(input(2000, 5000)).is_err());
    assert!(store.payment(cash).is_err());
    assert!(store.payment(bank).is_err());
    store.post_mixed_payment(input(4000, 3000)).unwrap();
    let receipt = json!(store.customer_payment_receipt(bank).unwrap());
    assert_eq!(
        receipt,
        json!(store.customer_payment_receipt(cash).unwrap())
    );
    assert_eq!(receipt["cashPaise"], 2500);
    assert_eq!(receipt["bankPaise"], 4500);
    assert_eq!(receipt["totalPaise"], 7000);
    assert_eq!(receipt["allocations"][0]["reference"], first.invoice_number);
    assert_eq!(receipt["allocations"][0]["amountPaise"], 4000);
    assert_eq!(
        receipt["allocations"][1]["reference"],
        second.invoice_number
    );
    assert_eq!(receipt["allocations"][1]["amountPaise"], 3000);
    store.post_mixed_payment(input(4000, 3000)).unwrap();
    let outstanding = store
        .outstanding_documents(
            PaymentDirection::CustomerReceipt,
            sale.invoice_date,
            Some(sale.customer_id),
            10,
            0,
        )
        .unwrap();
    assert_eq!(
        outstanding
            .iter()
            .map(|row| row.outstanding_paise)
            .sum::<i64>(),
        2440
    );
}

#[test]
fn searches_across_months_and_uses_due_dates_without_changing_books() {
    use crate::storage::document_terms::BillKind;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, mut sale) = dated_fixture(&mut store, "2025-04-01", "2025-11-01");
    let november = sale.invoice_date;
    let january: NaiveDate = "2026-01-03".parse().unwrap();
    let due: NaiveDate = "2026-01-10".parse().unwrap();
    sale.lines[0].quantity_milli = 1000;
    let first = store.post_sale(copy(&sale)).unwrap();
    sale.request_id = Uuid::new_v4();
    sale.invoice_date = january;
    sale.due_date = Some(due);
    let second = store.post_sale(copy(&sale)).unwrap();

    let supplier_id = supplier(&mut store, true);
    let mut purchase = bill(supplier_id, sale.lines[0].product_id);
    purchase.bill_date = january;
    purchase.supplier_reference = "Supplier%42".into();
    let bill = store.post_purchase(purchase).unwrap();
    let both = store
        .search_documents("customer", None, None, Some(BillKind::Sale), 0)
        .unwrap();
    assert_eq!(json!(both)[0]["id"], json!(second.id));
    assert_eq!(json!(both)[1]["id"], json!(first.id));
    assert_eq!(
        store
            .search_documents("customer", Some(january), None, Some(BillKind::Sale), 0)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        json!(store.search_documents("%42", None, None, None, 0).unwrap())[0]["id"],
        json!(bill.id)
    );
    assert!(store
        .search_documents("%42", None, None, Some(BillKind::Sale), 0)
        .unwrap()
        .is_empty());

    assert_eq!(
        store.sales_invoice(second.id).unwrap()["dueDate"],
        json!(due)
    );
    assert!(store
        .set_document_due_date(BillKind::Sale, second.id, Some(november))
        .is_err());
    let before = json!(store.balance_sheet(january).unwrap());
    store
        .set_document_due_date(BillKind::Sale, second.id, None)
        .unwrap();
    store
        .set_document_due_date(BillKind::Purchase, bill.id, Some(due))
        .unwrap();
    assert_eq!(before, json!(store.balance_sheet(january).unwrap()));
    assert!(store.sales_invoice(second.id).unwrap()["dueDate"].is_null());
    let outstanding_bill = store
        .outstanding_document(PaymentDirection::SupplierPayment, due, bill.id)
        .unwrap()
        .unwrap();
    assert_eq!(outstanding_bill.due_date.as_deref(), Some("2026-01-10"));
    assert_eq!(outstanding_bill.outstanding_paise, bill.payable_paise);
    let target = store
        .outstanding_document(PaymentDirection::CustomerReceipt, due, second.id)
        .unwrap()
        .unwrap();
    assert_eq!(target.party_id, sale.customer_id.to_string());
    store
        .post_payment(PaymentInput {
            request_id: Uuid::new_v4(),
            direction: PaymentDirection::CustomerReceipt,
            party_id: sale.customer_id,
            payment_date: due,
            mode: PaymentMode::Bank,
            reference: None,
            allocations: vec![AllocationInput {
                document_id: second.id,
                amount_paise: target.outstanding_paise,
            }],
        })
        .unwrap();
    assert!(store
        .outstanding_document(PaymentDirection::CustomerReceipt, due, second.id)
        .unwrap()
        .is_none());
}

#[test]
fn reversal_reopens_balances_on_its_effective_date_and_preserves_audit() {
    use super::payments::ReversePaymentInput;
    use crate::storage::document_terms::BillKind;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let invoice = store.post_sale(copy(&sale)).unwrap();
    let paid_on = sale.invoice_date;
    let reversed_on = paid_on.checked_add_days(chrono::Days::new(1)).unwrap();
    let cash = Uuid::new_v4();
    let bank = Uuid::new_v4();
    store.post_mixed_payment(serde_json::from_value(json!({
        "cashRequestId":cash,"bankRequestId":bank,"direction":"customer_receipt","partyId":sale.customer_id,
        "documentId":invoice.id,"paymentDate":paid_on,"cashPaise":4800,"bankPaise":7000
    })).unwrap()).unwrap();
    let input = |id| ReversePaymentInput {
        payment_id: id,
        date: reversed_on,
        reason: "Payment allocated by mistake".into(),
    };
    let review = json!(store.reverse_payment(input(bank), true).unwrap());
    assert_eq!(review["paymentCount"], 2);
    assert_eq!(review["totalPaise"], 11800);
    assert!(store
        .outstanding_document(PaymentDirection::CustomerReceipt, reversed_on, invoice.id)
        .unwrap()
        .is_none());

    let result = json!(store.reverse_payment(input(bank), false).unwrap());
    assert_eq!(result, review);
    assert_eq!(
        json!(store.reverse_payment(input(cash), false).unwrap()),
        review
    );
    assert!(store
        .outstanding_document(PaymentDirection::CustomerReceipt, paid_on, invoice.id)
        .unwrap()
        .is_none());
    let reopened = store
        .outstanding_document(PaymentDirection::CustomerReceipt, reversed_on, invoice.id)
        .unwrap()
        .unwrap();
    assert_eq!(reopened.outstanding_paise, 11800);
    let history = json!(store
        .bill_payment_history(BillKind::Sale, invoice.id)
        .unwrap());
    assert_eq!(history.as_array().unwrap().len(), 4);
    assert!(history
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["kind"] == "payment_reversal" && entry["amountPaise"] == -7000));
    assert_eq!(
        store.payment(cash).unwrap()["reversal"]["date"],
        json!(reversed_on)
    );
    assert!(store.customer_payment_receipt(cash).is_err());
    let cash_book = json!(store
        .money_book(MoneyAccount::Cash, paid_on, reversed_on, 20, 0)
        .unwrap());
    assert_eq!(cash_book["receiptsPaise"], 4800);
    assert_eq!(cash_book["paymentsPaise"], 4800);
    assert_eq!(cash_book["closingPaise"], 0);
    assert!(cash_book["rows"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["sourceType"] == "payment_reversal"));
    let backdated = PaymentInput {
        request_id: Uuid::new_v4(),
        direction: PaymentDirection::CustomerReceipt,
        party_id: sale.customer_id,
        payment_date: paid_on,
        mode: PaymentMode::Bank,
        reference: None,
        allocations: vec![AllocationInput {
            document_id: invoice.id,
            amount_paise: 11800,
        }],
    };
    assert!(store.post_payment(backdated).is_err());
}

#[test]
fn supplier_payment_reversal_restores_payables_and_bank_balance() {
    use super::payments::ReversePaymentInput;
    use crate::storage::document_terms::BillKind;
    let mut store = Store::from_connection(Connection::open_in_memory().unwrap()).unwrap();
    let (_, sale) = fixture(&mut store);
    let supplier_id = supplier(&mut store, true);
    let purchase = store
        .post_purchase(bill(supplier_id, sale.lines[0].product_id))
        .unwrap();
    let payment_id = Uuid::new_v4();
    let paid_on = purchase.bill_date;
    store
        .post_payment(PaymentInput {
            request_id: payment_id,
            direction: PaymentDirection::SupplierPayment,
            party_id: supplier_id,
            payment_date: paid_on,
            mode: PaymentMode::Bank,
            reference: Some("Bank transfer".into()),
            allocations: vec![AllocationInput {
                document_id: purchase.id,
                amount_paise: purchase.payable_paise,
            }],
        })
        .unwrap();
    let date = paid_on.checked_add_days(chrono::Days::new(1)).unwrap();
    store
        .reverse_payment(
            ReversePaymentInput {
                payment_id,
                date,
                reason: "Transfer rejected".into(),
            },
            false,
        )
        .unwrap();
    let bill = store
        .outstanding_document(PaymentDirection::SupplierPayment, date, purchase.id)
        .unwrap()
        .unwrap();
    assert_eq!(bill.outstanding_paise, purchase.payable_paise);
    let history = json!(store
        .bill_payment_history(BillKind::Purchase, purchase.id)
        .unwrap());
    assert_eq!(history[1]["recordId"], json!(payment_id));
    let bank_book = json!(store
        .money_book(MoneyAccount::Bank, paid_on, date, 20, 0)
        .unwrap());
    assert_eq!(bank_book["receiptsPaise"], purchase.payable_paise);
    assert_eq!(bank_book["paymentsPaise"], purchase.payable_paise);
    assert_eq!(bank_book["closingPaise"], 0);
}
