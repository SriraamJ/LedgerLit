use std::{env, fs, path::PathBuf};

use chrono::NaiveDate;
use ledgerlit::storage::{
    sales::{filing::FilingFrequency, quotations::QuoteStatus, ProductInput},
    transaction_drafts::DraftKind,
    Store,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

fn input<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("valid demo input")
}

fn date(value: &str) -> NaiveDate {
    value.parse().expect("valid demo date")
}

fn gstin(prefix: &str) -> String {
    let alphabet = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let sum: usize = prefix
        .bytes()
        .rev()
        .enumerate()
        .map(|(index, ch)| {
            let value = alphabet.iter().position(|&digit| digit == ch).unwrap();
            let product = value * if index % 2 == 0 { 2 } else { 1 };
            product / 36 + product % 36
        })
        .sum();
    format!("{prefix}{}", char::from(alphabet[(36 - sum % 36) % 36]))
}

fn draft(party: Uuid, product: Uuid, series: Uuid, reference: &str) -> Value {
    json!({
        "partyId":party,"saleType":"b2b","customerName":"","customerPhone":"",
        "customerGstin":"","customerState":"33","customerAddress":"","supplierName":"",
        "paymentMode":"credit","cash":"","bank":"","partySearch":"","date":"2026-12-17",
        "dueDate":"2027-01-16","pos":"33","seriesId":series,"reference":reference,
        "rcm":false,"locationId":"","replacementReference":null,"cashRequestId":Uuid::new_v4(),
        "bankRequestId":Uuid::new_v4(),
        "lines":[{"key":"sample-line","productId":product,"search":"","quantity":"2",
                  "price":"250","rate":"18","discount":"0","treatment":"taxable","itcStatus":"eligible"}]
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("Pass a new demo folder.")?);
    fs::create_dir(&folder)?;
    let mut store = Store::open(&folder.join("ledgerlit.sqlite3"))?;
    let owner_password = env::var("LEDGERLIT_SAMPLE_OWNER_PASSWORD").unwrap_or_else(|_| "LedgerLitDemo24".into());
    let owner = store.create_company(input(json!({
        "legalName":"DEMO - Indigo Workshop Supplies","tradeName":"DEMO - Indigo Workshop",
        "gstin":gstin("33AAACD0000A1Z"),"stateCode":"33","address":"12 Sample Street, Chennai 600001",
        "taxpayerType":"regular","effectiveOn":"2026-04-01","financialYearStartsOn":"2026-04-01",
        "ownerName":"Demo Owner","ownerPassword":owner_password
    })))?;
    store.grant_auditor("Demo Auditor", "246810")?;
    store.save_invoice_design(input(json!({
        "displayName":"DEMO - Indigo Workshop","logo":null,"bankName":"Example Test Bank",
        "accountName":"Indigo Workshop Demo","accountNumber":"000000001234","ifsc":"DEMO0000001"
    })))?;
    store.set_gstr1_filing_frequency(date("2026-07-01"), FilingFrequency::Quarterly)?;
    store.set_gstr1_filing_frequency(date("2026-10-01"), FilingFrequency::Monthly)?;

    let mut party = |kind, name, state, tax_id: Option<String>, phone| {
        store.save_party_details(
            kind,
            None,
            input(json!({
                "name":name,"stateCode":state,"gstin":tax_id,
                "billingAddress":"8 Example Lane, Demo District","phone":phone
            })),
        )
    };
    let local = party(
        "customer",
        "Demo - Harbor Engineering",
        "33",
        Some(gstin("33AAACH0000A1Z")),
        "0000000001",
    )?;
    let interstate = party(
        "customer",
        "Demo - Plateau Fabricators",
        "29",
        Some(gstin("29AAACP0000A1Z")),
        "0000000002",
    )?;
    let counter = party(
        "customer",
        "Demo - Counter Customer",
        "33",
        None,
        "0000000003",
    )?;
    let consumer = party(
        "customer",
        "Demo - Interstate Consumer",
        "29",
        None,
        "0000000004",
    )?;
    let supplier = party(
        "supplier",
        "Demo - Meridian Tools",
        "33",
        Some(gstin("33AAACM0000A1Z")),
        "0000000005",
    )?;
    let other_supplier = party(
        "supplier",
        "Demo - Western Fasteners",
        "27",
        Some(gstin("27AAACW0000A1Z")),
        "0000000006",
    )?;

    let mut product = |name: &str, barcode: &str, price, opening, cost, hsn: &str, minimum| {
        store.create_product_with_minimum(
            ProductInput {
                name: name.into(),
                barcode: Some(barcode.into()),
                sale_price_paise: price,
                gst_bps: 1800,
                opening_date: date("2026-04-01"),
                opening_milli: opening,
                opening_unit_cost_paise: cost,
            },
            Some(hsn),
            Some("NOS"),
            Some(minimum),
        )
    };
    let bolts = product(
        "Demo - Hex Bolt Kit",
        "00000101",
        25_000,
        50_000,
        14_000,
        "73181500",
        12_000,
    )?;
    let gauges = product(
        "Demo - Pressure Gauge",
        "00000102",
        1_200_000,
        30_000,
        710_000,
        "90262000",
        5_000,
    )?;
    let spanners = product(
        "Demo - Workshop Spanner",
        "00000103",
        79_000,
        16_000,
        43_000,
        "8204",
        6_000,
    )?;
    let couplings = product(
        "Demo - Steel Coupling",
        "00000104",
        48_000,
        2_000,
        28_000,
        "73079990",
        5_000,
    )?;
    let blades = product(
        "Demo - Saw Blade",
        "00000105",
        129_000,
        8_000,
        69_000,
        "82023900",
        2_000,
    )?;
    let depot = store.add_stock_location("Demo - Dispatch Bay")?;

    let series = store.create_invoice_series(date("2026-12-01"), "DEMO-S")?;
    let credit_series = store.create_credit_note_series(date("2026-12-01"), "DEMO-CN")?;
    let mut buy = |party, reference, bill_date, due_date, state, product, qty, cost| {
        store.post_purchase(input(json!({
            "requestId":Uuid::new_v4(),"supplierId":party,"supplierReference":reference,
            "billDate":bill_date,"dueDate":due_date,"placeOfSupply":state,"localTax":"sgst",
            "reverseCharge":false,"lines":[{"productId":product,"quantityMilli":qty,
                "unitPricePaise":cost,"gstBps":1800,"itcStatus":"eligible"}]
        })))
    };
    let purchase = buy(
        supplier,
        "DEMO-P101",
        "2026-08-03",
        "2026-09-02",
        "33",
        bolts,
        30_000,
        14_500,
    )?;
    buy(
        other_supplier,
        "DEMO-P102",
        "2026-11-10",
        "2026-12-10",
        "33",
        gauges,
        7_000,
        730_000,
    )?;
    buy(
        supplier,
        "DEMO-P103",
        "2026-12-03",
        "2027-01-02",
        "33",
        spanners,
        10_000,
        45_000,
    )?;
    let cancelled_purchase = buy(
        supplier,
        "DEMO-P104",
        "2026-12-07",
        "2027-01-06",
        "33",
        blades,
        2_000,
        72_000,
    )?;
    store.cancel_purchase_bill(
        input(json!({
            "billId":cancelled_purchase.id,"date":"2026-12-09","reason":"Demo duplicate bill"
        })),
        false,
    )?;

    let mut sell = |party, day, due, state, product, quantity, discount| {
        store.post_sale(input(json!({
            "requestId":Uuid::new_v4(),"customerId":party,"seriesId":series,
            "invoiceDate":day,"dueDate":due,"placeOfSupply":state,"localTax":"sgst",
            "lines":[{"productId":product,"quantityMilli":quantity,"discountPaise":discount}]
        })))
    };
    let old = sell(local, "2026-08-18", "2026-09-17", "33", bolts, 15_000, 1000)?;
    sell(
        interstate,
        "2026-10-12",
        "2026-11-11",
        "29",
        spanners,
        4_000,
        0,
    )?;
    sell(local, "2026-11-19", "2026-12-10", "33", gauges, 2_000, 0)?;
    let paid = sell(
        counter,
        "2026-12-04",
        "2026-12-04",
        "33",
        spanners,
        2_000,
        0,
    )?;
    sell(
        consumer,
        "2026-12-07",
        "2027-01-06",
        "29",
        gauges,
        10_000,
        0,
    )?;
    let unpaid = sell(local, "2026-12-09", "2026-12-14", "33", bolts, 8_000, 0)?;
    let cancelled = sell(counter, "2026-12-11", "2026-12-11", "33", blades, 1_000, 0)?;
    store.cancel_sales_invoice(
        input(json!({
            "invoiceId":cancelled.id,"date":"2026-12-12","reason":"Demo order withdrawn"
        })),
        false,
    )?;

    store.post_mixed_payment(input(json!({
        "cashRequestId":Uuid::new_v4(),"bankRequestId":Uuid::new_v4(),
        "direction":"customer_receipt","partyId":counter,"documentId":paid.id,
        "paymentDate":"2026-12-04","cashPaise":80000,"bankPaise":paid.total_paise-80000,
        "reference":"DEMO-MIX-01"
    })))?;
    let receipt = store.post_payment(input(json!({
        "requestId":Uuid::new_v4(),"direction":"customer_receipt","partyId":local,
        "paymentDate":"2026-12-10","mode":"bank","reference":"DEMO-REVERSE-01",
        "allocations":[{"documentId":old.id,"amountPaise":50000}]
    })))?;
    store.reverse_payment(
        input(json!({
            "paymentId":receipt.id,"date":"2026-12-15","reason":"Demo bank receipt entered twice"
        })),
        false,
    )?;
    store.post_payment(input(json!({
        "requestId":Uuid::new_v4(),"direction":"customer_receipt","partyId":local,
        "paymentDate":"2026-12-16","mode":"bank","reference":"DEMO-MULTI-01",
        "allocations":[{"documentId":old.id,"amountPaise":10000},{"documentId":unpaid.id,"amountPaise":20000}]
    })))?;
    store.post_payment(input(json!({
        "requestId":Uuid::new_v4(),"direction":"supplier_payment","partyId":supplier,
        "paymentDate":"2026-12-12","mode":"bank","reference":"DEMO-SUP-01",
        "allocations":[{"documentId":purchase.id,"amountPaise":20000}]
    })))?;
    store.receive_customer_advance(input(json!({
        "requestId":Uuid::new_v4(),"customerId":interstate,"date":"2026-12-11",
        "mode":"bank","amountPaise":50000,"reference":"DEMO-ADV-01"
    })))?;
    let credit = store.post_sales_credit_note(input(json!({
        "requestId":Uuid::new_v4(),"invoiceId":paid.id,"seriesId":credit_series,
        "noteDate":"2026-12-14","reason":"Demo return of one spanner",
        "taxTreatment":{"kind":"gst","eligibilityReference":"DEMO-RETURN-01","annualReturnFiledOn":null},
        "lines":[{"linePosition":1,"adjustment":{"kind":"goods_return","quantityMilli":1000}}]
    })))?;
    store.post_customer_refund(input(json!({
        "requestId":Uuid::new_v4(),"creditNoteId":credit.id,"date":"2026-12-15",
        "mode":"cash","amountPaise":30000,"reference":"DEMO-REF-01","reason":"Demo partial cash refund"
    })))?;
    store.post_stock_transfer(input(json!({
        "requestId":Uuid::new_v4(),"productId":bolts,"fromLocationId":null,"toLocationId":depot,
        "date":"2026-12-16","quantityMilli":6000,"reason":"Demo warehouse transfer"
    })))?;
    for (kind, name, party, item, reference) in [
        (
            DraftKind::Sale,
            "Demo - Harbor Engineering",
            local,
            bolts,
            "",
        ),
        (
            DraftKind::Purchase,
            "Demo - Meridian Tools",
            supplier,
            couplings,
            "DEMO-P-DRAFT",
        ),
    ] {
        store.save_transaction_draft(
            kind,
            Uuid::new_v4(),
            None,
            name,
            input(draft(party, item, series, reference)),
        )?;
    }

    let valid_until = chrono::Local::now().date_naive() + chrono::Days::new(14);
    let quote_input = |quantity, price| {
        input(json!({
            "customerId":local,"placeOfSupply":"33","localTax":"sgst","validUntil":valid_until,
            "terms":"Payment within 30 days. Collect from the Chennai workshop.",
            "lines":[{"productId":bolts,"quantityMilli":quantity,"unitPricePaise":price,
                      "discountPaise":1000,"treatment":"taxable"}]
        }))
    };
    let quote = json!(store.save_quotation(None, None, quote_input(3_000, 24_000))?);
    let quote_id = quote["id"].as_str().unwrap().parse()?;
    store.save_quotation(Some(quote_id), Some(1), quote_input(5_000, 23_500))?;
    store.set_quote_status(quote_id, 2, QuoteStatus::Sent)?;
    store.set_quote_status(quote_id, 3, QuoteStatus::Accepted)?;
    store.save_quotation(None, None, quote_input(2_000, 25_000))?;
    for (product, warehouse, minimum, lead) in [
        (bolts, None, 60_000, 10),
        (bolts, Some(depot), 7_000, 8),
        (couplings, None, 5_000, 6),
    ] {
        store.set_reorder_policy(input(json!({
            "productId":product,"locationId":warehouse,"minimumMilli":minimum,"supplierId":supplier,"leadDays":lead
        })))?;
    }

    fn show(label: &str, value: impl Serialize) {
        println!("{label} {}", serde_json::to_string(&value).unwrap());
    }
    let balance = store.balance_sheet(date("2026-12-18"))?;
    assert_eq!(balance.difference_paise, 0, "demo books should balance");
    fs::write(
        folder.join("Original Demo Books.ledgerlit-backup"),
        store.create_backup()?,
    )?;
    show("Demo owner", owner.display_name);
    show(
        "December sales",
        [
            paid.invoice_number,
            unpaid.invoice_number,
            cancelled.invoice_number,
        ],
    );
    show(
        "December trial balance difference in paise",
        balance.difference_paise,
    );
    Ok(())
}
