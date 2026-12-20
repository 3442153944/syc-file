export type ReleasePlatform = 'android' | 'windows' | 'linux'

/** 与桌面服务端稳定版本算法保持一致，避免不同 SemVer 被映射成同一个整数。 */
export function desktopVersionCode(version: string): number | null {
  const match = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.exec(version.trim())
  if (!match) return null
  const [major, minor, patch] = match.slice(1).map(Number)
  const code = major * 10000 + minor * 100 + patch
  return minor <= 99 && patch <= 99 && Number.isSafeInteger(code) ? code : null
}

/** 只识别原生构建脚本产物，平台、架构和版本均从同一个本地文件名取得。 */
export function inferDesktopArtifact(name: string) {
  const match = /^filesync-native_(\d+\.\d+\.\d+)_(x64-setup\.exe|arm64-setup\.exe|amd64\.deb|arm64\.deb)$/i.exec(name)
  if (!match || !desktopVersionCode(match[1])) return null
  const suffix = match[2].toLowerCase()
  return {
    version: match[1],
    arch: suffix.startsWith('arm64') ? 'aarch64' : 'x86_64',
    bundle: suffix.endsWith('.exe') ? 'slint-nsis' : 'slint-deb',
  }
}

/** Web 预检签名格式和受信注释。实际文件验签由持有发布公钥的服务端执行。 */
export function releaseSignature(raw: string, name: string, platform: ReleasePlatform): string {
  const artifact = inferDesktopArtifact(name)
  if (!artifact || platform !== (artifact.bundle === 'slint-nsis' ? 'windows' : 'linux')) {
    throw new Error('请选择与平台匹配的 filesync-native 安装包')
  }
  try {
    const sig = raw.trim()
    const encoded = sig.startsWith('untrusted comment:') ? btoa(Array.from(new TextEncoder().encode(raw), b => String.fromCharCode(b)).join('')) : sig
    if (encoded.length > 16384) throw Error()
    const lines = atob(encoded).trimEnd().split(/\r?\n/)
    if (lines.length !== 4 || !lines[0].startsWith('untrusted comment:')) throw Error()
    const packet = atob(lines[1])
    if (packet.length !== 74 || !packet.startsWith('ED') || atob(lines[3]).length !== 64) throw Error()
    const expected = ['filesync-native', artifact.bundle, platform, artifact.arch, artifact.version].join('|')
    if (lines[2] !== 'trusted comment: ' + expected) throw Error()
    return encoded
  } catch {
    throw new Error('需要匹配当前安装包、平台、架构和版本的新版 .sig 签名')
  }
}
