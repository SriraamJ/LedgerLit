/// <reference types="vite/client" />
import * as pdfMake from "pdfmake/build/pdfmake"
import vfs from "pdfmake/build/vfs_fonts"
import type { ContentText, TDocumentDefinitions, TableCell } from "pdfmake/interfaces"
import bengali from "@fontsource/noto-sans-bengali/files/noto-sans-bengali-bengali-400-normal.woff?inline"
import devanagari from "@fontsource/noto-sans-devanagari/files/noto-sans-devanagari-devanagari-400-normal.woff?inline"
import gujarati from "@fontsource/noto-sans-gujarati/files/noto-sans-gujarati-gujarati-400-normal.woff?inline"
import gurmukhi from "@fontsource/noto-sans-gurmukhi/files/noto-sans-gurmukhi-gurmukhi-400-normal.woff?inline"
import kannada from "@fontsource/noto-sans-kannada/files/noto-sans-kannada-kannada-400-normal.woff?inline"
import malayalam from "@fontsource/noto-sans-malayalam/files/noto-sans-malayalam-malayalam-400-normal.woff?inline"
import oriya from "@fontsource/noto-sans-oriya/files/noto-sans-oriya-oriya-400-normal.woff?inline"
import tamil from "@fontsource/noto-sans-tamil/files/noto-sans-tamil-tamil-400-normal.woff?inline"
import telugu from "@fontsource/noto-sans-telugu/files/noto-sans-telugu-telugu-400-normal.woff?inline"
import { dayLabel } from "./data"
import type { CustomerReceipt } from "./customer-receipt"
import type { invoicePrintData } from "./invoice-print-data"
import { documentTemplates } from "./document-templates"

const scripts = [
  ["Bengali", /\p{Script=Bengali}/u, bengali],
  ["Devanagari", /\p{Script=Devanagari}/u, devanagari],
  ["Gujarati", /\p{Script=Gujarati}/u, gujarati],
  ["Gurmukhi", /\p{Script=Gurmukhi}/u, gurmukhi],
  ["Kannada", /\p{Script=Kannada}/u, kannada],
  ["Malayalam", /\p{Script=Malayalam}/u, malayalam],
  ["Oriya", /\p{Script=Oriya}/u, oriya],
  ["Tamil", /\p{Script=Tamil}/u, tamil],
  ["Telugu", /\p{Script=Telugu}/u, telugu],
] as const

pdfMake.addVirtualFileSystem(vfs)
for (const [name, , asset] of scripts) {
  const file = name + ".woff"
  pdfMake.addVirtualFileSystem({ [file]: asset.slice(asset.indexOf(",") + 1) })
  pdfMake.addFonts({ [name]: { normal: file, bold: file, italics: file, bolditalics: file } })
}

function multilingual(value: string) {
  const spans: { text: string; font: string }[] = []
  for (const char of value) {
    const previous = spans.at(-1)
    const font = /[\u200c\u200d]/u.test(char) ? previous?.font ?? "Roboto"
      : scripts.find(([, pattern]) => pattern.test(char))?.[0] ?? "Roboto"
    if (previous?.font === font) previous.text += char
    else spans.push({ text: char, font })
  }
  return spans
}

type Invoice = ReturnType<typeof invoicePrintData>
const text = (value: string): ContentText => ({ text: multilingual(value) })
const right = (value: string): ContentText => ({ ...text(value), alignment: "right" })

export async function makeInvoicePdf(invoice: Invoice): Promise<Uint8Array<ArrayBuffer>> {
  const palette = documentTemplates[invoice.template]
  const classic = invoice.template === "classic"
  const signature = invoice.template === "signature"
  const lines: TableCell[][] = [invoice.labels.map((label, index) => ({
    text: label, bold: true, alignment: index > 1 ? "right" : "left",
    color: signature ? "#ffffff" : palette.ink,
    fillColor: signature ? palette.heading : palette.paper,
  }))]
  for (const item of invoice.items) {
    lines.push([
      text(item.discount ? `${item.name}\nDiscount INR ${item.discount}` : item.name),
      text(item.hsnSac || "—"), right(item.quantity || "—"), ...(!invoice.credit ? [right(item.price)] : []),
      right(item.net), right(item.taxable), right(item.rate ? `${item.gst}\n${item.rate}` : item.gst),
    ])
  }
  const doc: TDocumentDefinitions = {
    info: { title: `${invoice.title} ${invoice.reference}`, author: invoice.supplierName },
    pageSize: "A4",
    pageMargins: [38, 40, 38, 42],
    defaultStyle: { fontSize: 9, lineHeight: 1.15, color: palette.ink },
    footer: (page, pages) => ({ text: `${page} / ${pages}`, alignment: "right", margin: [38, 12, 38, 0], fontSize: 8, color: palette.muted }),
    content: [
      { table: { widths: ["*"], body: [[{ columns: [
        { width: "*", stack: [
          ...(invoice.logo ? [{ image: invoice.logo, fit: [100, 48] as [number, number] }] : []),
          { ...text(invoice.displayName || invoice.supplierName), fontSize: 18, bold: true },
          ...(invoice.displayName ? [text(invoice.supplierName)] : []),
          ...(invoice.supplierAddress ? [text(invoice.supplierAddress)] : []),
          ...(invoice.gstin ? [text(`GSTIN ${invoice.gstin}`)] : []),
        ] },
        { width: 155, stack: [{ ...right(invoice.title), fontSize: 14, bold: true },
          right(`${invoice.quotation ? "Quotation" : invoice.credit ? "Credit note" : "Invoice"} no. ${invoice.reference}`),
          right(`Issued ${invoice.date}`), ...(invoice.dueDate ? [right(`${invoice.quotation ? "Valid until" : "Payment due"} ${invoice.dueDate}`)] : []),
          ...(invoice.status ? [{ ...right(invoice.status), bold: true }] : [])] },
      ], columnGap: 16, color: palette.headerInk, fillColor: palette.heading,
      margin: classic ? [0, 0, 0, 6] : [12, 12, 12, 11] }]] },
      layout: { vLineWidth: () => 0, hLineWidth: index => index === 1 ? signature ? 3 : 1 : 0,
        hLineColor: () => palette.accent, paddingLeft: () => 0, paddingRight: () => 0 },
      margin: [0, 0, 0, 15] },
      { columns: [
        { width: "*", stack: [{ text: invoice.quotation ? "Prepared for" : invoice.credit ? "Credit to" : "Bill to", bold: true, color: palette.accent }, text(invoice.customerName),
          ...(invoice.customerAddress ? [text(invoice.customerAddress)] : []),
          ...(invoice.customerGstin ? [text(`GSTIN ${invoice.customerGstin}`)] : []),
          ...(invoice.customerPhone ? [text(invoice.customerPhone)] : [])] },
        { width: 140, stack: [
          ...(invoice.placeOfSupply ? [text(`Place of supply: ${invoice.placeOfSupply}`)] : []),
          ...(invoice.credit && invoice.originalReference ? [text(`Original invoice: ${invoice.originalReference}`),
            ...(invoice.originalDate ? [text(invoice.originalDate)] : [])] : []),
        ] },
      ], columnGap: 16, margin: [0, 0, 0, 14] },
      ...(invoice.credit && invoice.reason ? [{ ...text(`Reason for credit: ${invoice.reason}`), margin: [0, 0, 0, 10] as [number, number, number, number] }] : []),
      ...(invoice.cancellationDate ? [{ ...text(`Cancelled effective ${invoice.cancellationDate}\n${invoice.cancellationReason}`),
        margin: [0, 0, 0, 10] as [number, number, number, number] }] : []),
      { layout: { hLineWidth: () => 0.6, vLineWidth: () => 0, hLineColor: () => palette.rule,
        paddingTop: () => 6, paddingBottom: () => 6,
        fillColor: row => signature && row > 0 && row % 2 === 0 ? palette.paper : null }, table: { headerRows: 1,
        widths: invoice.credit ? ["*", 48, 54, 68, 68, 68] : ["*", 42, 48, 63, 63, 63, 61], body: lines } },
      { columns: [
        { width: "*", stack: [{ text: "Amount in words", bold: true }, text(invoice.amountInWords),
          ...(invoice.bank ? [text(`Bank details\n${invoice.bank.bankName} · ${invoice.bank.accountName}\nAccount ${invoice.bank.accountNumber} · IFSC ${invoice.bank.ifsc}`)] : [])] },
        { width: 208, layout: "lightHorizontalLines", table: {
          widths: ["*", "auto"],
          body: invoice.totals.map(([key, value], index) => {
            const bold = index === invoice.totals.length - 1
            const fill = bold && !classic ? { fillColor: signature ? palette.heading : palette.paper, color: signature ? "#ffffff" : palette.accent } : {}
            return [{ text: key, bold, ...fill }, { ...right(bold ? "INR " + value : value), bold, ...fill }]
          }),
        } },
      ], columnGap: 16, margin: [0, 15, 0, 0] },
      ...(invoice.terms ? [
        { text: "Terms and conditions", bold: true, color: palette.accent, margin: [0, 17, 0, 4] as [number, number, number, number] },
        text(invoice.terms),
      ] : []),
    ],
  }
  return new Uint8Array(await pdfMake.createPdf(doc).getBuffer())
}

export async function makeCustomerReceiptPdf(receipt: CustomerReceipt): Promise<Uint8Array<ArrayBuffer>> {
  const currency = new Intl.NumberFormat("en-IN", { minimumFractionDigits: 2, maximumFractionDigits: 2 })
  const amount = (paise: number) => currency.format(paise / 100)
  const label = receipt.cashPaise && receipt.bankPaise ? "Mixed · Cash and bank" : receipt.cashPaise ? "Cash" : "Bank"
  const rows: TableCell[][] = [[
    { text: "Document", bold: true }, { text: "Document date", bold: true },
    { text: "Amount applied (INR)", bold: true, alignment: "right" },
  ], ...receipt.allocations.map(item => [
    text(item.openingBalance ? `Opening balance · ${item.reference}` : item.reference),
    text(dayLabel(item.documentDate)), right(amount(item.amountPaise)),
  ])]
  const doc: TDocumentDefinitions = {
    info: { title: "Customer payment receipt", author: receipt.companyName },
    pageSize: "A4",
    pageMargins: [38, 40, 38, 42],
    defaultStyle: { font: "Roboto", fontSize: 10, color: "#182232" },
    content: [
      { ...text(receipt.companyName), bold: true, fontSize: 17 },
      ...(receipt.gstin ? [text(`GSTIN ${receipt.gstin}`)] : []),
      { text: "Payment receipt", bold: true, fontSize: 22, margin: [0, 20, 0, 14] },
      text(`Receipt ID ${receipt.id}`),
      text(`Received from ${receipt.customerName}`),
      text(`Payment date ${dayLabel(receipt.paymentDate)}`),
      text(`Payment method ${label}`),
      ...(receipt.reference ? [text(`Reference ${receipt.reference}`)] : []),
      {
        layout: "lightHorizontalLines",
        margin: [0, 18, 0, 14],
        table: { headerRows: 1, widths: ["*", "auto", "auto"], body: rows },
      },
      ...(receipt.cashPaise && receipt.bankPaise ? [right(`Cash INR ${amount(receipt.cashPaise)} · Bank INR ${amount(receipt.bankPaise)}`)] : []),
      { ...right(`Total received INR ${amount(receipt.totalPaise)}`), fontSize: 13, bold: true, margin: [0, 6, 0, 0] },
    ],
  }
  return new Uint8Array(await pdfMake.createPdf(doc).getBuffer())
}
