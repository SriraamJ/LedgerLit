# Reference data for GST checks

`hsn-sac.json` contains membership codes extracted from the supplied GST Portal-style `HSN_SAC.xlsx`. The workbook SHA-256 is `6922fbe13c7185e18e79cc799cf2acb75d54f8f7b3dcbc089bf4e7c42f559e29`. The extraction uses the `HSN_CD` and `SAC_CD` columns. Text values retain leading zeroes, embedded whitespace is removed, and integral numeric SAC entries use their decimal spelling. Five HSN rows with unsupported lengths were omitted pending verification. The resulting sets contain 21,928 HSN codes and 681 SAC codes.

`uqc-goods.json` contains the goods unit codes in the NIC e-way bill developer master. This is the provisional reference for the desktop goods workflow. Any filing-period differences, including service unit handling, need verification against the intended GSTR-1 Offline Tool before upload generation is enabled. [NIC master codes](https://docs.ewaybillgst.gov.in/apidocs/master-codes-list.html)

The packaged references let the desktop app check membership offline. A filing release still requires effective-period master coverage and verified upload schemas.

## GSTR-1 compatibility example

The user's auditor confirmed that the GST Portal successfully processed the supplied Vyapar JSON for September 2026 (`fp: "092026"`, payload version `GST3.2.2`). Its SHA-256 is `975c525c9fa1e59a4420f7cd85c9a714dc9579b0f524c6b73cfc7cf90c80f31e`. The original stays outside the repository.

This example covers B2B invoices (`b2b`), B2C small supplies (`b2cs`), the two Table 12 HSN summaries (`hsn_b2b` and `hsn_b2c`), and Table 13 documents issued (`doc_issue.doc_det`).

The supplied September 2026 GST Portal download, identified by the user with Returns Offline Tool v3.2.4, also uses `doc_issue.doc_det` with numeric `doc_num` values. It includes a B2B invoice, a B2B HSN row, and a document range. The original stays outside the repository. Its SHA-256 is `1f8c67e92553a8943244a2cd2cebcd8506c2affced46a0278e263968a7527216`. The two examples belong to different GSTINs and establish field shape for the sections they cover.

The supplied **GSTR1 – Save GSTR1 data** request schema uses `doc_issue.doc_det_new` with a string `doc_num`. Its SHA-256 is `dc7da4a034712ae3cc588d8cecd06287614f05b42c0a973c0dd513babcb52fc7`. It has no declared JSON Schema dialect, and the strict validator reports an unknown `flag` keyword when run with draft-07. The September preview retains `doc_issue.doc_det`. The user reported Portal acceptance of the file tested before the credit note update. The new `cdnr` and `cdnur` fields follow the supplied request schema for those sections. A Portal processing result for a file containing credit notes is still pending.

The monthly preview uses the same offline envelope with the selected period in `fp`. The supplied request schema describes the split Table 12 layout used from May 2025. The GST Portal guide describes the combined layout from May 2021 through April 2025, and historical JSON examples use `hsn.data` for that layout. The combined preview still needs verification against a period-matched Offline Tool file or GST Portal processing result. [GST Portal GSTR-1 guide](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm) · [Historical JSON example](https://www.odoo.com/sv_SE/forum/hjalp-1/gstr1-quarterly-return-filing-error-due-to-incorrect-json-generated-by-odoo-269957)

Table 5 uses the supplied `b2cl` request shape, with invoices nested under the place-of-supply code. Each rate row carries taxable value, IGST and cess. The GST Portal guide and Offline Tool manual describe Table 5 and the August 2024 threshold change. A Portal processing result containing Table 5 is still pending. [GST Portal GSTR-1 guide](https://tutorial.gst.gov.in/userguide/returns/Creation_of_Outward_Supplies_Return_in_GSTR-1.htm) · [Returns Offline Tool guide](https://tutorial.gst.gov.in/downloads/invoiceuploadofflineutility.pdf#page=49)
