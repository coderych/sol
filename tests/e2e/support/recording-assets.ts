// 独立可解码的 32×24 红色 GIF，作为已有封装结果的恢复夹具，不模拟读屏。
export function redGif() {
  const codes: number[] = [];
  for (let pixel = 0; pixel < 32 * 24; pixel++) codes.push(4, 1);
  codes.push(5);
  const bytes = Buffer.alloc(Math.ceil((codes.length * 3) / 8));
  for (let index = 0; index < codes.length; index++) {
    const bit = index * 3;
    bytes[bit >> 3] |= codes[index]! << (bit & 7);
    if ((bit & 7) > 5) bytes[(bit >> 3) + 1] |= codes[index]! >> (8 - (bit & 7));
  }
  const blocks: Buffer[] = [];
  for (let offset = 0; offset < bytes.length; offset += 255) {
    const chunk = bytes.subarray(offset, offset + 255);
    blocks.push(Buffer.from([chunk.length]), chunk);
  }
  return Buffer.concat([
    Buffer.from("GIF89a"),
    Buffer.from([
      32, 0, 24, 0, 128, 0, 0, 0, 0, 0, 255, 0, 0, 33, 249, 4, 0, 10, 0, 0, 0, 44, 0, 0, 0, 0, 32,
      0, 24, 0, 0, 2,
    ]),
    ...blocks,
    Buffer.from([0, 59]),
  ]);
}
