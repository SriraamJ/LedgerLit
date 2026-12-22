import { createHash } from "node:crypto"
import { spawnSync } from "node:child_process"
import { mkdtemp, rmdir, truncate, unlink, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { expect, it } from "vitest"
import { compareReference } from "./verify-gstr1-reference.mjs"

// Generic schemas exercise the verifier. No GSTN field names are inferred here.
const exampleSchema = {
  $schema: "https://json-schema.org/draft-07/schema#",
  type: "object",
  required: ["entries", "label"],
  additionalProperties: false,
  properties: {
    entries: { type: "array", items: { type: "integer", minimum: 1 }, minItems: 1 },
    label: { type: "string" },
  },
}
const run = (schema, sample) => spawnSync(process.execPath, [
  fileURLToPath(new URL("./verify-gstr1-reference.mjs", import.meta.url)), schema, sample,
], { encoding: "utf8" })

it("validates a matching pair against the explicitly declared dialect", () => {
  expect(compareReference(exampleSchema, { entries: [1], label: "Example" })).toEqual({
    draft: "draft-07", matchesSchema: true, issues: [],
  })
})

it("reports missing properties, unsupported properties and invalid values with JSON pointers", () => {
  const result = compareReference(exampleSchema, { entries: [0], "a/b~c": true })
  expect(result.matchesSchema).toBe(false)
  expect(result.issues.map(({ path, rule }) => [path, rule])).toEqual(expect.arrayContaining([
    ["/label", "required"], ["/entries/0", "minimum"], ["/a~1b~0c", "additionalProperties"],
  ]))
})

it("supports a documented older draft and a modern tuple schema", () => {
  const schema = { type: "integer", minimum: 0, exclusiveMinimum: true }
  expect(compareReference(schema, 0, "draft-04").matchesSchema).toBe(false)
  expect(compareReference(schema, 1, "draft-04").matchesSchema).toBe(true)
  const legacy = { $schema: "http://json-schema.org/draft-06/schema#", type: "integer", const: 42 }
  expect(compareReference(legacy, 41).matchesSchema).toBe(false)
  const intermediate = { $schema: "https://json-schema.org/draft/2019-09/schema", type: "string", format: "date" }
  expect(compareReference(intermediate, "2025-02-29").matchesSchema).toBe(false)
  const current = {
    $schema: "https://json-schema.org/draft/2020-12/schema",
    type: "array", prefixItems: [{ type: "integer" }], items: false,
  }
  expect(compareReference(current, [1]).matchesSchema).toBe(true)
  expect(compareReference(current, [1, 2]).matchesSchema).toBe(false)
})

it("requires known dialects and fails on unresolved references and unknown keywords", () => {
  expect(() => compareReference({ type: "object" }, {})).toThrow("no dialect")
  expect(() => compareReference(exampleSchema, {}, "draft-04")).toThrow("differs")
  expect(() => compareReference({
    $schema: exampleSchema.$schema, $ref: "https://example.invalid/missing.json",
  }, {})).toThrow("resolve reference")
  expect(() => compareReference({
    $schema: exampleSchema.$schema, inventedKeyword: true,
  }, {})).toThrow("unknown keyword")
})

it("checks local files, fingerprints their original bytes and rejects invalid or oversized samples", async () => {
  const directory = await mkdtemp(join(tmpdir(), "ledgerlit-gstr1-reference-"))
  const schemaFile = join(directory, "schema.json")
  const sampleFile = join(directory, "sample.json")
  try {
    const schemaBytes = JSON.stringify(exampleSchema, null, 2) + "\n"
    const sampleBytes = '\uFEFF{"entries":[1],"label":"Example"}\n'
    await writeFile(schemaFile, schemaBytes)
    await writeFile(sampleFile, sampleBytes)
    const valid = run(schemaFile, sampleFile)
    expect(valid.status, valid.stderr).toBe(0)
    expect(JSON.parse(valid.stdout)).toEqual({
      draft: "draft-07", matchesSchema: true, issues: [],
      schemaSha256: createHash("sha256").update(schemaBytes).digest("hex"),
      sampleSha256: createHash("sha256").update(sampleBytes).digest("hex"),
    })
    await writeFile(sampleFile, '{"entries":[0],"label":"Example"}')
    const mismatch = run(schemaFile, sampleFile)
    expect(mismatch.status).toBe(1)
    expect(JSON.parse(mismatch.stdout).issues).toEqual([
      { path: "/entries/0", rule: "minimum", message: "must be >= 1" },
    ])
    await writeFile(sampleFile, Buffer.from([0xff, 0xfe, 0x7b]))
    const malformed = run(schemaFile, sampleFile)
    expect(malformed.status).toBe(1)
    expect(malformed.stderr).toContain("valid UTF-8 JSON")
    await truncate(sampleFile, 5 * 1024 * 1024 + 1)
    const oversized = run(schemaFile, sampleFile)
    expect(oversized.status).toBe(1)
    expect(oversized.stderr).toContain("no larger than 5 MiB")
  } finally {
    await Promise.all([unlink(schemaFile), unlink(sampleFile)])
    await rmdir(directory)
  }
})
