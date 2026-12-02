/// <reference types="node" />
import { randomBytes } from "node:crypto"
import {
  mkdir,
  mkdtemp,
  open,
  readFile,
  readdir,
  rename,
  rm,
  symlink,
  writeFile
} from "node:fs/promises"
import { tmpdir } from "node:os"
import { basename, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"
import { captureCommand, runCommand, runTask, WORKSPACE_ROOT } from "./task-process.ts"

const packaging = join(WORKSPACE_ROOT, "packaging", "native")

function required(name: string): string {
  const value = process.env[name]
  if (!value) throw new Error(`Missing ${name}`)
  return value
}

async function decodedFile(dir: string, filename: string, variable: string): Promise<string> {
  const path = join(dir, filename)
  await writeFile(path, Buffer.from(required(variable), "base64"), { mode: 0o600, flag: "wx" })
  return path
}

async function notaryCredentials(dir: string) {
  const profile = process.env.HERON_NOTARY_PROFILE
  if (profile) return ["--keychain-profile", profile]
  const key = process.env.APPLE_API_KEY ?? (await decodedFile(dir, "notary.p8", "APPLE_API_KEY_P8"))
  return [
    "--key",
    key,
    "--key-id",
    required("APPLE_API_KEY_ID"),
    "--issuer",
    required("APPLE_API_ISSUER")
  ]
}

async function importCertificate(dir: string, keychain: string) {
  const link = process.env.CSC_LINK
  const certificate = link
    ? link.startsWith("file:")
      ? fileURLToPath(link)
      : resolve(link)
    : await decodedFile(dir, "certificate.p12", "MAC_CSC_LINK")
  const passphrase = process.env.CSC_KEY_PASSWORD ?? required("MAC_CSC_KEY_PASSWORD")
  const password = randomBytes(32).toString("hex")
  // captureCommand omits arguments from logs, including keychain and import passwords.
  await captureCommand("security", ["create-keychain", "-p", password, keychain])
  await captureCommand("security", ["unlock-keychain", "-p", password, keychain])
  await captureCommand("security", [
    "import",
    certificate,
    "-k",
    keychain,
    "-P",
    passphrase,
    "-T",
    "/usr/bin/codesign"
  ])
  await captureCommand("security", [
    "set-key-partition-list",
    "-S",
    "apple-tool:,apple:,codesign:",
    "-s",
    "-k",
    password,
    keychain
  ])
}

async function identity(keychain?: string) {
  const list = await captureCommand("security", [
    "find-identity",
    "-v",
    "-p",
    "codesigning",
    ...(keychain ? [keychain] : [])
  ])
  const identities = Array.from(
    list.matchAll(/\b([A-Fa-f0-9]{40})\s+"(Developer ID Application: [^"]+)"/g)
  )
  const choice = process.env.CSC_NAME
  const matches = identities.filter(
    ([, sha, name]) => !choice || sha?.toLowerCase() === choice.toLowerCase() || name === choice
  )
  if (matches.length !== 1 || !matches[0]?.[1])
    throw new Error(
      "Select exactly one valid Developer ID Application identity with CSC_NAME (full name or SHA-1)"
    )
  return matches[0][1]
}

const machMagic = new Set([
  0xfeedface, 0xcefaedfe, 0xfeedfacf, 0xcffaedfe, 0xcafebabe, 0xbebafeca, 0xcafebabf, 0xbfbafeca
])
async function isMachO(path: string) {
  const file = await open(path, "r")
  try {
    const header = Buffer.alloc(4)
    const { bytesRead } = await file.read(header, 0, 4, 0)
    return bytesRead === 4 && machMagic.has(header.readUInt32BE())
  } finally {
    await file.close()
  }
}

type Sign = (path: string, entitlements?: string) => Promise<void>

// Sign code inside each bundled plug-in before sealing the bundle itself.
async function signPluginTree(directory: string, sign: Sign): Promise<void> {
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name)
    if (entry.isDirectory()) {
      await signPluginTree(path, sign)
      if (/\.(?:vst3|clap|bundle|framework|app|xpc|appex)$/i.test(entry.name)) await sign(path)
    } else if (entry.isFile() && (await isMachO(path))) {
      await runCommand("lipo", ["-verify_arch", "x86_64", "arm64", path])
      await sign(path)
    }
  }
}

async function notarize(artifact: string, credentials: string[]) {
  const response: unknown = JSON.parse(
    await captureCommand("xcrun", [
      "notarytool",
      "submit",
      artifact,
      ...credentials,
      "--wait",
      "--output-format",
      "json"
    ])
  )
  if (
    !response ||
    typeof response !== "object" ||
    !("status" in response) ||
    response.status !== "Accepted"
  ) {
    const id =
      response &&
      typeof response === "object" &&
      "id" in response &&
      typeof response.id === "string"
        ? response.id
        : "unknown"
    throw new Error(`Apple did not accept ${basename(artifact)} (submission ${id})`)
  }
}

async function main() {
  if (process.platform !== "darwin")
    throw new Error("Signing and notarization require a macOS host")
  const version = (await readFile(join(WORKSPACE_ROOT, "VERSION"), "utf8")).trim()
  const output = join(WORKSPACE_ROOT, "release", "native")
  await mkdir(output, { recursive: true })
  const stage = await mkdtemp(join(output, ".sign-"))
  const privateDir = await mkdtemp(join(tmpdir(), "heron-native-sign-"))
  const keychain =
    process.env.CSC_LINK || process.env.MAC_CSC_LINK
      ? join(privateDir, "signing.keychain-db")
      : undefined
  try {
    const credentials = await notaryCredentials(privateDir)
    if (keychain) await importCertificate(privateDir, keychain)
    const certificate = await identity(keychain)
    const sign: Sign = async (path, entitlements) => {
      await runCommand("codesign", [
        "--force",
        "--sign",
        certificate,
        "--timestamp",
        "--options",
        "runtime",
        ...(keychain ? ["--keychain", keychain] : []),
        ...(entitlements ? ["--entitlements", entitlements] : []),
        path
      ])
    }
    const source = join(stage, "image")
    await runCommand("cmake", [
      "--install",
      join(WORKSPACE_ROOT, "target", "native-package"),
      "--prefix",
      source
    ])
    const app = join(source, "Heron Native.app")
    const contents = join(app, "Contents")
    await signPluginTree(join(contents, "Resources", "plugins"), sign)
    const macFiles = await readdir(join(contents, "MacOS"))
    if (macFiles.includes("crashpad_handler")) {
      await signPluginTree(join(contents, "Frameworks"), sign)
      const handler = join(contents, "MacOS", "crashpad_handler")
      await runCommand("lipo", ["-verify_arch", "x86_64", "arm64", handler])
      await sign(handler)
    }
    for (const executable of ["heron-vst3-probe", "heron-clap-probe", "heron-native-desktop"]) {
      const path = join(contents, "MacOS", executable)
      await runCommand("lipo", ["-verify_arch", "x86_64", "arm64", path])
      if (executable !== "heron-native-desktop")
        await sign(path, join(packaging, "macos-probe.entitlements"))
    }
    await sign(app, join(packaging, "macos-host.entitlements"))
    await runCommand("codesign", ["--verify", "--deep", "--strict", "--verbose=2", app])
    const archive = join(stage, "Heron.zip")
    await runCommand("ditto", ["-c", "-k", "--keepParent", app, archive])
    await notarize(archive, credentials)
    await runCommand("xcrun", ["stapler", "staple", app])
    await runCommand("xcrun", ["stapler", "validate", app])
    await runCommand("spctl", ["--assess", "--type", "execute", app])
    await symlink("/Applications", join(source, "Applications"))
    const name = `Heron-Native-${version}-Darwin-universal.dmg`
    const dmg = join(stage, name)
    await runCommand("hdiutil", [
      "create",
      "-volname",
      "Heron Native",
      "-srcfolder",
      source,
      "-format",
      "UDZO",
      dmg
    ])
    await runCommand("codesign", [
      "--sign",
      certificate,
      "--timestamp",
      "--identifier",
      "live.minori.heron.native.dmg",
      ...(keychain ? ["--keychain", keychain] : []),
      dmg
    ])
    await notarize(dmg, credentials)
    await runCommand("xcrun", ["stapler", "staple", dmg])
    await runCommand("xcrun", ["stapler", "validate", dmg])
    await runCommand("spctl", [
      "--assess",
      "--type",
      "open",
      "--context",
      "context:primary-signature",
      dmg
    ])
    await rename(dmg, join(output, name))
    console.log(join(output, name))
  } finally {
    try {
      if (keychain)
        await captureCommand("security", ["delete-keychain", keychain]).catch(() => undefined)
    } finally {
      await rm(privateDir, { recursive: true, force: true })
      await rm(stage, { recursive: true, force: true })
    }
  }
}

if (import.meta.main) await runTask(main)
