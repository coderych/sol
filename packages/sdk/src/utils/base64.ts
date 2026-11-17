const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
export function encodeBase64(bytes: Uint8Array): string {
  let result = "";
  for (let i = 0; i < bytes.length; i += 3) {
    const value = (bytes[i]! << 16) | ((bytes[i + 1] ?? 0) << 8) | (bytes[i + 2] ?? 0);
    result +=
      alphabet[(value >> 18) & 63]! +
      alphabet[(value >> 12) & 63]! +
      (i + 1 < bytes.length ? alphabet[(value >> 6) & 63]! : "=") +
      (i + 2 < bytes.length ? alphabet[value & 63]! : "=");
  }
  return result;
}
export function decodeBase64(value: string): Uint8Array {
  const bytes: number[] = [];
  let buffer = 0,
    bits = 0;
  for (const char of value.replace(/=+$/, "")) {
    const index = alphabet.indexOf(char);
    if (index < 0) throw new Error("二进制响应编码无效");
    buffer = (buffer << 6) | index;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      bytes.push((buffer >> bits) & 255);
    }
  }
  return new Uint8Array(bytes);
}
