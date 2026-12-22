use super::*;

impl Posting<'_> {
    pub(super) fn check_stock_order(&self, source: &Source<'_>, product: &str) -> Result<()> {
        let later_issue = self.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM stock_movements m
             LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
             WHERE m.company_id=?1 AND m.product_id=?2 AND l.location_id IS ?4
             AND m.movement_date>?3 AND m.source_type IN ('sales_invoice','stock_adjustment','stock_transfer','purchase_credit_note','purchase_bill_cancellation')
             AND m.deleted_at IS NULL)",
            params![self.company(), product, source.date, source.location],
            |row| row.get::<_, bool>(0),
        )?;
        if later_issue {
            return Err(Error::Invalid(
                "This stock posting predates an existing sale, stock count, or transfer at this location.",
            ));
        }
        Ok(())
    }

    pub(super) fn receive_stock(
        &self,
        source: &Source<'_>,
        product: &str,
        purchase_line: Option<&str>,
        supplier_batch_line: Option<&str>,
        quantity: i64,
        value: i64,
    ) -> Result<String> {
        self.check_stock_order(source, product)?;
        let lot = Uuid::new_v4().to_string();
        self.tx.execute(
            "INSERT INTO stock_lots (id, company_id, product_id, purchase_line_id, received_on,
              receipt_sequence, received_milli, received_value_paise, remaining_milli,
              remaining_value_paise, created_at, updated_at, device_id, location_id)
             VALUES (?1,?2,?3,?4,?5,
              (SELECT coalesce(max(receipt_sequence),0)+1 FROM stock_lots WHERE company_id=?2 AND product_id=?3),
              ?6,?7,?6,?7,?8,?8,?9,?10)",
            params![lot, self.company(), product, purchase_line, source.date, quantity, value, self.stamp, self.device, source.location],
        )?;
        if let Some(batch) = supplier_batch_line {
            self.tx.execute(
                "UPDATE stock_lots SET supplier_batch_line_id=?1 WHERE company_id=?2 AND id=?3",
                params![batch, self.company(), lot],
            )?;
        }
        self.movement(source, product, &lot, None, quantity, value)
    }

    pub(super) fn issue_stock(
        &self,
        source: &Source<'_>,
        product: &str,
        line: Option<&str>,
        quantity: i64,
    ) -> Result<i64> {
        self.issue_fifo(source, product, line, quantity, None)
    }

    pub(super) fn return_purchase_stock(
        &self,
        source: &Source<'_>,
        product: &str,
        purchase_line: &str,
        quantity: i64,
    ) -> Result<i64> {
        self.check_stock_order(source, product)?;
        self.ensure_unreserved_stock(product, source.location, source.date, quantity)?;
        let (lot, available, value): (String, i64, i64) = self.tx.query_row(
            "SELECT id,remaining_milli,remaining_value_paise FROM stock_lots
             WHERE company_id=?1 AND purchase_line_id=?2 AND location_id IS ?3 AND deleted_at IS NULL",
            params![self.company(),purchase_line,source.location],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
        ).optional()?.filter(|(_, available, _)| quantity <= *available).ok_or(Error::Invalid(
            "The original purchase lot has insufficient stock at its receiving location.",
        ))?;
        let cost = scaled(quantity, value, available)?;
        self.tx.execute(
            "UPDATE stock_lots SET remaining_milli=remaining_milli-?1,remaining_value_paise=remaining_value_paise-?2,
             updated_at=?3,device_id=?4,version=version+1 WHERE company_id=?5 AND id=?6",
            params![quantity,cost,self.stamp,self.device,self.company(),lot],
        )?;
        self.movement(source, product, &lot, None, -quantity, -cost)?;
        Ok(cost)
    }

    pub(super) fn issue_fifo(
        &self,
        source: &Source<'_>,
        product: &str,
        line: Option<&str>,
        quantity: i64,
        destination: Option<&Source<'_>>,
    ) -> Result<i64> {
        self.check_stock_order(source, product)?;
        self.ensure_unreserved_stock(product, source.location, source.date, quantity)?;
        let mut quantity_to_issue = quantity;
        let mut cost = 0;
        while quantity_to_issue > 0 {
            let (lot, remaining, book_value): (String, i64, i64) = self
                .tx
                .query_row(
                    "SELECT id, remaining_milli, remaining_value_paise FROM stock_lots
                 WHERE company_id=?1 AND product_id=?2 AND received_on<=?3
                 AND remaining_milli>0 AND deleted_at IS NULL AND location_id IS ?4
                 ORDER BY received_on,receipt_sequence LIMIT 1",
                    params![self.company(), product, source.date, source.location],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or(Error::Invalid(
                    "There is insufficient stock for this posting.",
                ))?;
            let issued = quantity_to_issue.min(remaining);
            let issued_value = scaled(issued, book_value, remaining)?;
            self.post_lot_issue(
                source,
                product,
                line,
                &lot,
                issued,
                issued_value,
                destination,
            )?;
            quantity_to_issue -= issued;
            cost = add(cost, issued_value)?;
        }
        Ok(cost)
    }

    pub(super) fn post_lot_issue(
        &self,
        source: &Source<'_>,
        product: &str,
        line: Option<&str>,
        lot: &str,
        issued: i64,
        issued_value: i64,
        destination: Option<&Source<'_>>,
    ) -> Result<()> {
        self.tx.execute(
            "UPDATE stock_lots SET remaining_milli=remaining_milli-?1,
             remaining_value_paise=remaining_value_paise-?2, updated_at=?3, device_id=?4,
             version=version+1 WHERE id=?5",
            params![issued, issued_value, self.stamp, self.device, lot],
        )?;
        self.movement(source, product, lot, line, -issued, -issued_value)?;
        if let Some(target) = destination {
            let supplier_batch_line: Option<String> = self.tx.query_row(
                "SELECT supplier_batch_line_id FROM stock_lots WHERE company_id=?1 AND id=?2",
                params![self.company(), lot],
                |row| row.get(0),
            )?;
            self.receive_stock(
                target,
                product,
                None,
                supplier_batch_line.as_deref(),
                issued,
                issued_value,
            )?;
        }
        Ok(())
    }

    pub(super) fn restore_issued_stock(
        &self,
        source: &Source<'_>,
        invoice: &str,
        line: &str,
        product: &str,
        original_quantity: i64,
        original_cost: i64,
        quantity: i64,
    ) -> Result<i64> {
        let mut query = self.tx.prepare(
            "SELECT m.id,-m.quantity_milli,-m.value_paise,
                coalesce((SELECT sum(r.quantity_milli) FROM stock_movements r
                          WHERE r.company_id=m.company_id AND r.return_of_movement_id=m.id
                          AND r.deleted_at IS NULL),0),
                coalesce((SELECT sum(r.value_paise) FROM stock_movements r
                          WHERE r.company_id=m.company_id AND r.return_of_movement_id=m.id
                          AND r.deleted_at IS NULL),0)
             FROM stock_movements m LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
             WHERE m.company_id=?1 AND m.source_type='sales_invoice' AND m.source_id=?2
               AND m.product_id=?4 AND m.deleted_at IS NULL AND
               (m.sale_line_id=?3 OR (m.sale_line_id IS NULL AND
                 (SELECT count(*) FROM sales_lines WHERE company_id=?1 AND invoice_id=?2 AND product_id=?4)=1))
             ORDER BY m.rowid",
        )?;
        let rows = query
            .query_map(params![self.company(), invoice, line, product], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let (issued, booked) = rows
            .iter()
            .fold((0i128, 0i128), |(q, v), (_, quantity, cost, _, _)| {
                (q + i128::from(*quantity), v + i128::from(*cost))
            });
        if issued != i128::from(original_quantity) || booked != i128::from(original_cost) {
            return Err(Error::Invalid(
                "The original stock issue cannot be verified for this line.",
            ));
        }
        let mut to_restore = quantity;
        let mut restored_value = 0;
        for (movement, issued, cost, already_returned, already_restored) in rows {
            if to_restore == 0 {
                break;
            }
            let remaining = issued - already_returned;
            if remaining == 0 {
                continue;
            }
            let units = to_restore.min(remaining);
            let value = scaled(units, cost - already_restored, remaining)?;
            self.restore_stock_issue(source, product, &movement, units, value)?;
            restored_value = add(restored_value, value)?;
            to_restore -= units;
        }
        if to_restore != 0 {
            return Err(Error::Invalid(
                "The original stock issues do not cover the return quantity.",
            ));
        }
        Ok(restored_value)
    }

    pub(super) fn restore_stock_issue(
        &self,
        source: &Source<'_>,
        product: &str,
        original_issue: &str,
        quantity: i64,
        value: i64,
    ) -> Result<()> {
        let supplier_batch_line: Option<String> = self.tx.query_row(
            "SELECT l.supplier_batch_line_id
             FROM stock_movements m LEFT JOIN stock_lots l ON l.company_id=m.company_id AND l.id=m.lot_id
             WHERE m.company_id=?1 AND m.id=?2",
            params![self.company(),original_issue], |row| row.get(0),
        )?;
        let receipt = self.receive_stock(
            source,
            product,
            None,
            supplier_batch_line.as_deref(),
            quantity,
            value,
        )?;
        self.tx.execute(
            "UPDATE stock_movements SET return_of_movement_id=?1 WHERE company_id=?2 AND id=?3",
            params![original_issue, self.company(), receipt],
        )?;
        Ok(())
    }
}
