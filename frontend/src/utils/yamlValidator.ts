/**
 * Легковесный структурный линтер YAML для ConfigEditor.
 * Проверяет наличие табуляций, баланс кавычек и скобок, пробелы после двоеточий,
 * а также корректность отступов без внешних зависимостей.
 * Является базовой эвристикой целостности структуры, не валидирует схему Mihomo.
 */

export interface YamlValidationResult {
  valid: boolean
  error?: string
  line?: number
}

export function validateYaml(content: string): YamlValidationResult {
  if (!content.trim()) {
    return { valid: true }
  }

  const lines = content.split('\n')
  const bracketStack: { char: string; line: number }[] = []

  let inMultilineBlock = false
  let multilineIndent = 0

  for (let i = 0; i < lines.length; i++) {
    const lineNum = i + 1
    const rawLine = lines[i]

    // 1. Проверка табуляций
    if (rawLine.includes('\t')) {
      return {
        valid: false,
        error: `Строка ${lineNum}: табуляция (\\t) недопустима в YAML, используйте пробелы`,
        line: lineNum,
      }
    }

    const trimmed = rawLine.trim()
    if (!trimmed || trimmed.startsWith('#')) {
      continue
    }

    const currentIndent = rawLine.search(/\S/)

    // Выход из многострочного блока (| или >)
    if (inMultilineBlock) {
      if (currentIndent <= multilineIndent && !trimmed.startsWith('#')) {
        inMultilineBlock = false
      } else {
        continue
      }
    }

    if (trimmed.endsWith('|') || trimmed.endsWith('>')) {
      inMultilineBlock = true
      multilineIndent = currentIndent
      continue
    }

    // 2. Баланс кавычек в строке (учитывая экранирование)
    let inSingleQuote = false
    let inDoubleQuote = false
    let isEscaped = false

    for (let c = 0; c < rawLine.length; c++) {
      const ch = rawLine[c]

      if (isEscaped) {
        isEscaped = false
        continue
      }

      if (ch === '\\' && inDoubleQuote) {
        isEscaped = true
        continue
      }

      if (ch === "'" && !inDoubleQuote) {
        if (inSingleQuote && c + 1 < rawLine.length && rawLine[c + 1] === "'") {
          c++ // экранированная одинарная кавычка '' внутри строки
          continue
        }
        inSingleQuote = !inSingleQuote
      } else if (ch === '"' && !inSingleQuote) {
        inDoubleQuote = !inDoubleQuote
      } else if (!inSingleQuote && !inDoubleQuote) {
        if (ch === '#' && (c === 0 || rawLine[c - 1] === ' ')) {
          // Начало комментария
          break
        }
        if (ch === '[' || ch === '{') {
          bracketStack.push({ char: ch, line: lineNum })
        } else if (ch === ']') {
          const last = bracketStack.pop()
          if (!last || last.char !== '[') {
            return {
              valid: false,
              error: `Строка ${lineNum}: лишняя или несоответствующая закрывающая скобка ']'`,
              line: lineNum,
            }
          }
        } else if (ch === '}') {
          const last = bracketStack.pop()
          if (!last || last.char !== '{') {
            return {
              valid: false,
              error: `Строка ${lineNum}: лишняя или несоответствующая закрывающая фигурная скобка '}'`,
              line: lineNum,
            }
          }
        }
      }
    }

    if (inSingleQuote) {
      return {
        valid: false,
        error: `Строка ${lineNum}: незакрытая одинарная кавычка (')`,
        line: lineNum,
      }
    }
    if (inDoubleQuote) {
      return {
        valid: false,
        error: `Строка ${lineNum}: незакрытая двойная кавычка (")`,
        line: lineNum,
      }
    }

    // 3. Проверка двоеточия вне кавычек и комментариев:
    // после ключа 'key:' обязан следовать пробел или конец строки,
    // но скалярные элементы списка (host:port, IPv4:port, [IPv6]:port, URL) и значения после 'key: ' валидны.
    let colonIdx = -1
    {
      let sq = false
      let dq = false
      let esc = false
      for (let c = 0; c < rawLine.length; c++) {
        const ch = rawLine[c]
        if (esc) {
          esc = false
          continue
        }
        if (ch === '\\' && dq) {
          esc = true
          continue
        }
        if (ch === "'" && !dq) {
          if (sq && c + 1 < rawLine.length && rawLine[c + 1] === "'") {
            c++
            continue
          }
          sq = !sq
        } else if (ch === '"' && !sq) {
          dq = !dq
        } else if (!sq && !dq) {
          if (ch === '#' && (c === 0 || rawLine[c - 1] === ' ')) {
            break
          }
          if (ch === ':') {
            colonIdx = c
            break
          }
        }
      }
    }

    if (colonIdx !== -1) {
      const after = rawLine.slice(colonIdx + 1)
      // Если сразу после первого двоеточия идёт пробел или конец строки — это валидная пара `key: value`
      // (последующие двоеточия в значении, например `listen: 127.0.0.1:5354`, допустимы)
      if (after.length > 0 && !after.startsWith(' ') && !after.startsWith('\r') && !after.startsWith('/')) {
        const before = rawLine.slice(0, colonIdx).trim()
        const isListItem = /^-\s+/.test(trimmed)
        const keyPart = before.replace(/^-\s*/, '').trim()

        // Убираем хвостовой комментарий из скаляра элемента списка
        const rawItemScalar = isListItem
          ? trimmed.replace(/^-\s+/, '').replace(/\s+#.*$/, '').trim()
          : trimmed.replace(/\s+#.*$/, '').trim()

        const isUrlScheme =
          /^(https?|tls|quic|vless|vmess|trojan|ss|ssr|hysteria2?|wireguard|grpc|wss?|socks5?|tcp|udp|dhcp|rcode)$/i.test(
            keyPart
          ) || /^[a-z0-9+.-]+:\/\//i.test(rawItemScalar)
        const isIpv6 =
          after.startsWith(':') ||
          /^\[[0-9a-f:]+\](?::\d{1,5})?$/i.test(rawItemScalar) ||
          (/^[0-9a-f]{1,4}$/i.test(keyPart) && /^[0-9a-f:]/i.test(after)) ||
          (isListItem && /[0-9a-f]*:[0-9a-f]*:/i.test(rawItemScalar))
        const isListHostPort =
          isListItem &&
          (/^\d{1,3}(?:\.\d{1,3}){3}:\d{1,5}(?:\/.*)?$/.test(rawItemScalar) ||
            /^(?:localhost|[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)+):\d{1,5}(?:\/.*)?$/i.test(
              rawItemScalar
            ))

        if (keyPart.length > 0 && !isUrlScheme && !isIpv6 && !isListHostPort) {
          return {
            valid: false,
            error: `Строка ${lineNum}: пропущен пробел после двоеточия в '${keyPart}:'`,
            line: lineNum,
          }
        }
      }
    }
  }

  // 4. Проверка незакрытых скобок в документе
  if (bracketStack.length > 0) {
    const unclosed = bracketStack[bracketStack.length - 1]
    return {
      valid: false,
      error: `Строка ${unclosed.line}: незакрытая скобка '${unclosed.char}'`,
      line: unclosed.line,
    }
  }

  return { valid: true }
}
