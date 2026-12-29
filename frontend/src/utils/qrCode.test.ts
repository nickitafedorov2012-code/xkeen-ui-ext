import { describe, it, expect } from 'vitest'
import { generateQrMatrix, generateQrSvg } from './qrCode'

describe('qrCode ISO/IEC 18004 compliance (BUG-060, BUG-061)', () => {
  it('BUG-061: writes top-left format info in ISO/IEC 18004 MSB->LSB order matching 0x77c4 (EC L, Mask 0)', () => {
    const matrix = generateQrMatrix('hello')
    const size = matrix.length
    expect(size).toBe(21) // Version 1

    const expectedFormat = 0x77c4
    const bit = (idx: number) => ((expectedFormat >>> idx) & 1) === 1

    // Top-left strip: (8,0)..(8,5), (8,7), (8,8), (7,8), (5,8)..(0,8) = b14..b0
    const topLeftCoords: Array<[number, number]> = [
      [8, 0], [8, 1], [8, 2], [8, 3], [8, 4], [8, 5],
      [8, 7], [8, 8], [7, 8],
      [5, 8], [4, 8], [3, 8], [2, 8], [1, 8], [0, 8],
    ]
    topLeftCoords.forEach(([r, c], idx) => {
      expect(matrix[r][c], `top-left format module (${r},${c}) bit ${14 - idx}`).toBe(bit(14 - idx))
    })

    // Top-right strip: (8, size-1..size-8) = b0..b7
    for (let i = 0; i < 8; i++) {
      expect(matrix[8][size - 1 - i], `top-right format bit ${i}`).toBe(bit(i))
    }

    // Bottom-left strip: (size-7..size-1, 8) = b8..b14
    for (let i = 0; i < 7; i++) {
      expect(matrix[size - 7 + i][8], `bottom-left format bit ${8 + i}`).toBe(bit(8 + i))
    }

    // Dark module at (size-8, 8)
    expect(matrix[size - 8][8]).toBe(true)
  })

  it('BUG-060: reserves and writes 18-bit BCH(18,6) version info for QR version >= 7 (v7 and v10)', () => {
    // Version 7 payload (~145 bytes > v6 max 134 bytes)
    const v7Payload = 'vless://' + 'a'.repeat(137)
    const m7 = generateQrMatrix(v7Payload)
    expect(m7.length).toBe(7 * 4 + 17) // 45x45

    // ISO/IEC 18004 Annex D version 7 BCH(18,6) = 0x07C94
    const v7Info = 0x07c94
    for (let i = 0; i < 6; i++) {
      for (let j = 0; j < 3; j++) {
        const expected = ((v7Info >>> (i * 3 + j)) & 1) === 1
        expect(m7[i][m7.length - 11 + j], `v7 top-right (${i},${j})`).toBe(expected)
        expect(m7[m7.length - 11 + j][i], `v7 bottom-left (${i},${j})`).toBe(expected)
      }
    }

    // Version 10 payload (~250 bytes, typical VLESS Reality URI)
    const v10Payload =
      'vless://11111111-2222-3333-4444-555555555555@example.com:443?encryption=none&security=reality&sni=www.microsoft.com&fp=chrome&pbk=' +
      'x'.repeat(115)
    const m10 = generateQrMatrix(v10Payload)
    expect(m10.length).toBe(10 * 4 + 17) // 57x57

    // ISO/IEC 18004 Annex D version 10 BCH(18,6) = 0x0A4D3
    const v10Info = 0x0a4d3
    for (let i = 0; i < 6; i++) {
      for (let j = 0; j < 3; j++) {
        const expected = ((v10Info >>> (i * 3 + j)) & 1) === 1
        expect(m10[i][m10.length - 11 + j], `v10 top-right (${i},${j})`).toBe(expected)
        expect(m10[m10.length - 11 + j][i], `v10 bottom-left (${i},${j})`).toBe(expected)
      }
    }

    // SVG data URL still generated cleanly
    const svgUrl = generateQrSvg(v10Payload)
    expect(svgUrl.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true)
  })
})
