#!/usr/bin/env node
/// <reference types="node" />
import { readFile, writeFile } from "node:fs/promises"

function normalizedPath(path: string): string {
  return path.replaceAll("\\", "/").replace(/\/$/u, "")
}

function isAbsolutePath(path: string): boolean {
  return path.startsWith("/") || /^[A-Za-z]:\//u.test(path)
}

function pathWithinWorkspace(path: string, workspace: string): string | undefined {
  const windowsPath = /^[A-Za-z]:\//u.test(path)
  if (windowsPath !== /^[A-Za-z]:\//u.test(workspace)) return undefined

  const comparedPath = windowsPath ? path.toLocaleLowerCase("en-US") : path
  const comparedWorkspace = windowsPath ? workspace.toLocaleLowerCase("en-US") : workspace
  if (comparedPath === comparedWorkspace) return ""
  if (!comparedPath.startsWith(`${comparedWorkspace}/`)) return undefined
  return path.slice(workspace.length + 1)
}

export function rewriteLcovPaths(source: string, workspaceRoot: string): string {
  const workspace = normalizedPath(workspaceRoot)
  return source.replace(/^SF:([^\r\n]+)/gmu, (line, path: string) => {
    const file = normalizedPath(path)
    if (!isAbsolutePath(file)) return `SF:${file.replace(/^\.\//u, "")}`
    const relative = pathWithinWorkspace(file, workspace)
    return relative === undefined ? line : `SF:${relative}`
  })
}

export async function rewriteLcovFile(path: string, workspace: string): Promise<void> {
  const source = await readFile(path, "utf8")
  await writeFile(path, rewriteLcovPaths(source, workspace))
}

if (import.meta.main) {
  const [, , path, ...extra] = process.argv
  if (!path || extra.length)
    throw new Error("Usage: node scripts/rewrite-lcov-paths.ts <lcov-path>")
  await rewriteLcovFile(path, process.env.GITHUB_WORKSPACE ?? process.cwd())
}
