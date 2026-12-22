import { createHash } from "node:crypto"
import { open } from "node:fs/promises"
import { createRequire } from "node:module"
import { pathToFileURL } from "node:url"
import Ajv from "ajv"
import Ajv2019 from "ajv/dist/2019.js"
import Ajv2020 from "ajv/dist/2020.js"
import AjvDraft04 from "ajv-draft-04"
import addFormats from "ajv-formats"

const require = createRequire(import.meta.url)
const maximumBytes = 5 * 1024 * 1024
const dialects = new Map([
  ["draft-04", { validator: AjvDraft04, uri: "http://json-schema.org/draft-04/schema#" }],
  ["draft-06", { validator: Ajv, uri: "http://json-schema.org/draft-06/schema#" }],
  ["draft-07", { validator: Ajv, uri: "http://json-schema.org/draft-07/schema#" }],
  ["draft-2019-09", { validator: Ajv2019, uri: "https://json-schema.org/draft/2019-09/schema" }],
  ["draft-2020-12", { validator: Ajv2020, uri: "https://json-schema.org/draft/2020-12/schema" }],
])

function dialectFor(schema, suppliedDraft) {
  if (!schema || typeof schema !== "object" || Array.isArray(schema)) {
    throw new Error("The schema must be a JSON object.")
  }
  if (suppliedDraft !== undefined && !dialects.has(suppliedDraft)) {
    throw new Error("Use a supported JSON Schema draft.")
  }
  if (!Object.hasOwn(schema, "$schema")) {
    if (suppliedDraft === undefined) {
      throw new Error("The schema has no dialect. Supply the draft stated in its source documentation.")
    }
    return suppliedDraft
  }

  const canonicalIdentifier = (uri) => uri.replace(/^https?:\/\//, "").replace(/#$/, "")
  const declaredDraft = [...dialects].find(([, dialect]) =>
    typeof schema.$schema === "string" &&
    /^https?:\/\//.test(schema.$schema) &&
    canonicalIdentifier(schema.$schema) === canonicalIdentifier(dialect.uri),
  )?.[0]
  if (!declaredDraft || (suppliedDraft !== undefined && suppliedDraft !== declaredDraft)) {
    throw new Error("The declared JSON Schema dialect is unsupported or differs from the supplied draft.")
  }
  return declaredDraft
}

function issuePath(error) {
  const property = error.params.missingProperty ?? error.params.additionalProperty
  if (typeof property !== "string") return error.instancePath
  return error.instancePath + "/" + property.replaceAll("~", "~0").replaceAll("/", "~1")
}

export function compareReference(schema, sample, suppliedDraft) {
  const draft = dialectFor(schema, suppliedDraft)
  const dialect = dialects.get(draft)
  const validator = new dialect.validator({
    allErrors: true,
    ownProperties: true,
    strictSchema: true,
    strictTypes: false,
    strictTuples: false,
  })
  if (draft === "draft-06") {
    validator.addMetaSchema(require("ajv/dist/refs/json-schema-draft-06.json"))
  }
  addFormats(validator)
  // Use the validator's registered meta-schema URI without changing the original file.
  const validate = validator.compile({ ...schema, $schema: dialect.uri })
  if (validate.$async) throw new Error("The reference schema must validate synchronously and offline.")
  const matchesSchema = validate(sample)
  return {
    draft,
    matchesSchema,
    issues: (validate.errors ?? []).map((error) => ({
      path: issuePath(error),
      rule: error.keyword,
      message: error.message,
    })),
  }
}

export async function readJson(path, label, reviver) {
  const file = await open(path, "r")
  try {
    const stat = await file.stat()
    if (!stat.isFile() || stat.size > maximumBytes) {
      throw new Error(`The ${label} must be a JSON file no larger than 5 MiB.`)
    }
    const buffer = Buffer.alloc(maximumBytes + 1)
    let used = 0
    while (used < buffer.length) {
      const { bytesRead } = await file.read(buffer, used, buffer.length - used, used)
      if (bytesRead === 0) break
      used += bytesRead
    }
    if (used > maximumBytes) throw new Error(`The ${label} exceeds 5 MiB.`)
    const bytes = buffer.subarray(0, used)
    let data
    try {
      data = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes), reviver)
    } catch {
      throw new Error(`The ${label} must contain valid UTF-8 JSON.`)
    }
    return { data, sha256: createHash("sha256").update(bytes).digest("hex") }
  } finally {
    await file.close()
  }
}

async function main(args) {
  if (args.length < 2 || args.length > 3) {
    throw new Error("Usage: npm run verify:gstr1-reference -- <schema.json> <offline-tool-sample.json> [draft]")
  }
  const [schemaPath, samplePath, draft] = args
  const [schema, sample] = await Promise.all([readJson(schemaPath, "schema"), readJson(samplePath, "sample")])
  const result = compareReference(schema.data, sample.data, draft)
  process.stdout.write(JSON.stringify({
    ...result, schemaSha256: schema.sha256, sampleSha256: sample.sha256,
  }, null, 2) + "\n")
  return result.matchesSchema ? 0 : 1
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = await main(process.argv.slice(2))
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}
