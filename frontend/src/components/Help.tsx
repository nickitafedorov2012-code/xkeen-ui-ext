import { useMemo, useState, type ReactNode } from 'react'
import type { StatusInfo } from '../types'
import { IconHelp } from './ui/Icons'

interface Props {
  status: StatusInfo | null
}

function SectionCard({ title, badge, icon, children }: { title: string; badge?: string; icon?: ReactNode; children: ReactNode }) {
  return (
    <section className="card" style={{ marginBottom: 16 }}>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 12, flexWrap: 'wrap', gap: 8 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          {icon ? <span style={{ fontSize: 18, display: 'inline-flex', alignItems: 'center' }}>{icon}</span> : null}
          <h2 style={{ margin: 0, fontSize: 16.5, color: 'var(--text)' }}>{title}</h2>
        </div>
        {badge && (
          <span className="badge" style={{ fontSize: 11, background: 'var(--panel-2)', border: '1px solid var(--border)', color: 'var(--accent)', whiteSpace: 'nowrap' }}>
            {badge}
          </span>
        )}
      </div>
      {children}
    </section>
  )
}

function P({ children }: { children: ReactNode }) {
  return <p style={{ margin: '6px 0', fontSize: 13.5, lineHeight: 1.6, color: 'var(--text)' }}>{children}</p>
}

function K({ children }: { children: ReactNode }) {
  return (
    <code style={{ background: 'var(--panel-2)', border: '1px solid var(--border)', borderRadius: 4, padding: '1px 6px', fontSize: 12.5, color: 'var(--accent)', fontFamily: 'Consolas, monospace', whiteSpace: 'nowrap' }}>
      {children}
    </code>
  )
}

function FeatureList({ items }: { items: { name: string; desc: ReactNode }[] }) {
  return (
    <ul style={{ listStyle: 'none', padding: 0, margin: '8px 0' }}>
      {items.map((it, idx) => (
        <li
          key={idx}
          style={{
            padding: '7px 0',
            borderBottom: idx === items.length - 1 ? 'none' : '1px solid rgba(255,255,255,0.06)',
            fontSize: 13.5,
            lineHeight: 1.5,
          }}
        >
          <strong style={{ color: 'var(--text)' }}>{it.name}:</strong>{' '}
          <span style={{ color: 'var(--muted)' }}>{it.desc}</span>
        </li>
      ))}
    </ul>
  )
}

export type SectionKey =
  | 'all'
  | 'quickstart'
  | 'failover'
  | 'zapret'
  | 'google-ai'
  | 'multiwan'
  | 'freesub'
  | 'vkturn'
  | 'devices'
  | 'traffic'
  | 'dnsmode'
  | 'diagnostics-smart'
  | 'rules-sim'
  | 'taskmanager'
  | 'backups'
  | 'lite'
  | 'editor'
  | 'shortcuts'
  | 'troubleshooting'

export default function Help({ status }: Props) {
  const [query, setQuery] = useState('')
  const [activeFilter, setActiveFilter] = useState<SectionKey>('all')

  const q = query.trim().toLowerCase()

  const matches = (key: SectionKey, ...keywords: string[]) => {
    if (activeFilter !== 'all' && activeFilter !== key) return false
    if (!q) return true
    return keywords.some((k) => k.toLowerCase().includes(q))
  }

  const sections = useMemo(
    () => [
      { key: 'all' as SectionKey, label: 'Все разделы' },
      { key: 'quickstart' as SectionKey, label: 'Быстрый старт' },
      { key: 'failover' as SectionKey, label: 'Failover и БС' },
      { key: 'zapret' as SectionKey, label: 'Zapret и Xbox' },
      { key: 'google-ai' as SectionKey, label: 'Google AI' },
      { key: 'multiwan' as SectionKey, label: 'Multi-WAN' },
      { key: 'freesub' as SectionKey, label: 'Подписки' },
      { key: 'vkturn' as SectionKey, label: 'VK-туннель' },
      { key: 'devices' as SectionKey, label: 'Устройства' },
      { key: 'traffic' as SectionKey, label: 'Трафик' },
      { key: 'dnsmode' as SectionKey, label: 'DNS и Fake-IP' },
      { key: 'diagnostics-smart' as SectionKey, label: 'Диагностика' },
      { key: 'rules-sim' as SectionKey, label: 'Правила' },
      { key: 'taskmanager' as SectionKey, label: 'Процессы и Swap' },
      { key: 'backups' as SectionKey, label: 'Бэкапы и Пресеты' },
      { key: 'lite' as SectionKey, label: 'Lite-режим' },
      { key: 'editor' as SectionKey, label: 'Редактор' },
      { key: 'shortcuts' as SectionKey, label: 'Горячие клавиши' },
      { key: 'troubleshooting' as SectionKey, label: 'Вопросы и Ошибки' },
    ],
    []
  )

  return (
    <div style={{ maxWidth: 980, margin: '0 auto' }}>
      <div className="card" style={{ marginBottom: 16 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 12 }}>
          <div>
            <h1 style={{ margin: '0 0 4px', fontSize: 20, color: 'var(--text)', display: 'flex', alignItems: 'center', gap: 8 }}>
              <IconHelp size={20} />
              <span>Руководство пользователя XKeen Route</span>
            </h1>
            <P>
              Понятная инструкция по всем возможностям панели без сложного технического жаргона.
              Установленная версия: <K>{status?.version || '1.17.2'}</K>.
            </P>
          </div>
          <div style={{ minWidth: 240, flex: 1, maxWidth: 360 }}>
            <input
              type="text"
              className="input"
              style={{ width: '100%', boxSizing: 'border-box' }}
              placeholder="Быстрый поиск по всем разделам..."
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
        </div>

        <div
          style={{
            display: 'flex',
            gap: 6,
            marginTop: 12,
            overflowX: 'auto',
            paddingBottom: 4,
            WebkitOverflowScrolling: 'touch',
          }}
          data-testid="help-filter-chips"
        >
          {sections.map((s) => (
            <button
              key={s.key}
              type="button"
              className={`btn sm ${activeFilter === s.key ? 'primary' : 'ghost'}`}
              style={{ fontSize: 12, padding: '4px 10px', whiteSpace: 'nowrap', flexShrink: 0 }}
              onClick={() => setActiveFilter(s.key)}
              data-testid={`help-chip-${s.key}`}
            >
              {s.label}
            </button>
          ))}
        </div>
      </div>

      {matches('quickstart', 'быстрый старт', 'подписка', 'добавить сервер', 'vless', 'настройка') && (
        <SectionCard title="Раздел 1: Быстрый старт (3 простых шага)" badge="Новичкам" icon="🚀">
          <P>Если вы впервые открыли панель, выполните эти 3 шага:</P>
          <FeatureList
            items={[
              {
                name: 'Шаг 1 — Добавьте серверы или подписку',
                desc: 'Перейдите на вкладку «Серверы». Вставьте ссылку подписки (https://...) или единичный ключ (vless://, trojan://, vmess://). Можно также включить «Бесплатные подписки» в 1 клик.',
              },
              {
                name: 'Шаг 2 — Выберите активный сервер',
                desc: 'Нажмите «Пинг всех» и кликните по подходящему серверу с минимальной задержкой. Трафик сразу пойдёт через него.',
              },
              {
                name: 'Шаг 3 — Настройте домены и устройства',
                desc: 'Во вкладке «Настройки» добавьте нужные сайты в список проксирования (или используйте готовые пресеты), а во вкладке «Устройства» выберите режим работы для каждого устройства в доме.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('failover', 'failover', 'резервирование', 'best-ping', 'автодетектор', 'бс', 'тспу', 'canary', 'зомби') && (
        <SectionCard title="Раздел 2: Best-Ping Failover и Автодетектор БС" badge="Надёжность" icon="⚡">
          <P>
            Система автоматического резервирования следит за задержкой и доступностью узлов, мгновенно переключая трафик при сбое.
          </P>
          <FeatureList
            items={[
              {
                name: 'Best-Ping Failover и цепочка приоритетов',
                desc: 'В разделе «Настройки → Резервирование» задайте цепочку узлов или используйте пресеты. При превышении порога пинга панель переключит роутер на следующий узел.',
              },
              {
                name: 'Canary / Soak Test (Тест возврата)',
                desc: 'Перед возвратом трафика на основной узел система выдерживает контрольное время стабильности, чтобы исключить частые переключения.',
              },
              {
                name: 'Карантин (Зомби-узлы)',
                desc: 'Нестабильные серверы временно помещаются в карантин и не участвуют в автовыборе до восстановления.',
              },
              {
                name: 'Автодетектор БС (ТСПУ)',
                desc: 'Постоянно проверяет РФ-маяки (DIRECT) и зарубежные узлы. При ковровой блокировке автоматически переводит трафик на шлюз белых списков [БС] и возвращает на VPS после снятия ограничений.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('zapret', 'zapret', 'nfqws', 'youtube', 'discord', 'dpi', 'xbox', 'fix_xbox_dns') && (
        <SectionCard title="Раздел 3: Zapret (NFQWS) и Xbox / Smart DNS" badge="DPI и Консоли" icon="🛡️">
          <P>
            Zapret работает на уровне сетевых пакетов без внешнего сервера, помогая открывать заблокированные ресурсы напрямую.
          </P>
          <FeatureList
            items={[
              {
                name: 'Запуск и пресеты Zapret',
                desc: 'Во вкладке «Zapret» выберите готовый профиль (например, YouTube / Discord) и включите службу. Примечание: автоматический подбор стратегии (Mini-Blockcheck) временно недоступен — используйте проверенные пресеты.',
              },
              {
                name: 'Xbox и Keenetic 1-click',
                desc: 'Для игровых консолей доступен режим без ручной настройки: нажмите кнопку «Применить DNS на Keenetic в 1 клик» в разделе Xbox DNS или используйте утилиту fix_xbox_dns.cmd на ПК.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('google-ai', 'google ai', 'flow', 'antigravity', 'fix_antigravity') && (
        <SectionCard title="Раздел 4: Google AI (Flow, Antigravity)" badge="ИИ-сервисы" icon="✨">
          <P>
            Специальный профиль маршрутизации для стабильной работы сервисов Google AI, Flow и IDE Antigravity.
          </P>
          <FeatureList
            items={[
              {
                name: 'Автоматическая маршрутизация доменов',
                desc: 'Включает проксирование доменов Google AI, Gemini, Flow и Antigravity через выбранный зарубежный узел.',
              },
              {
                name: 'Скрипт fix_antigravity.cmd',
                desc: 'Для Windows-ПК в комплекте предусмотрен скрипт fix_antigravity.cmd, который очищает локальный DNS-кэш и настраивает корректное разрешение имён для Antigravity.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('multiwan', 'multi-wan', 'мультиван', 'веса', 'балансировка', 'бан за 2 ip') && (
        <SectionCard title="Раздел 5: Multi-WAN (Суммирование и Хотсвап)" badge="Несколько провайдеров" icon="🌐">
          <P>
            Позволяет объединить несколько интернет-каналов (Ethernet, USB-модем, WISP Wi-Fi) для балансировки нагрузки и резервирования.
          </P>
          <FeatureList
            items={[
              {
                name: 'Веса каналов (Авто / Вручную)',
                desc: 'В автоматическом режиме трафик распределяется по скорости и пингу. В ручном режиме вы сами задаёте долю каждого канала в процентах.',
              },
              {
                name: 'Защита платных подписок от бана за 2 IP',
                desc: 'При включении этой опции все запросы к серверам подписок идут строго через один основной WAN-канал.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('freesub', 'бесплатные подписки', 'подписки', 'зеркала') && (
        <SectionCard title="Раздел 6: Бесплатные подписки" badge="Стартовые списки" icon="🎁">
          <P>
            Во вкладке «Серверы» можно в один клик добавить встроенные публичные пулы серверов (VPN и БС) с автоматическим обновлением.
          </P>
        </SectionCard>
      )}

      {matches('vkturn', 'vk', 'вк', 'туннель', 'csqtt', 'обход') && (
        <SectionCard title="Раздел 7: VK-туннель (csqtt://) — Звонки ВКонтакте" badge="Спецтранспорт" icon="🟣">
          <P>
            Поддержка туннелирования трафика через VK-транспорт (<K>csqtt://</K>) для обхода жёстких ограничений мобильных операторов и ТСПУ.
            Позволяет использовать Звонки ВКонтакте и другие VK-сервисы там, где они заблокированы.
          </P>
          <FeatureList
            items={[
              {
                name: 'Генератор исходящих (Outbound)',
                desc: 'Во вкладке «Серверы» используйте кнопку генератора для создания конфигурации VK-туннеля и добавления её в общий список узлов.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('devices', 'устройства', 'политики', 'mac', 'ip', 'игры', 'gaming') && (
        <SectionCard title="Раздел 8: Устройства и политики маршрутизации" badge="Локальная сеть" icon="📱">
          <P>
            Во вкладке «Устройства» отображаются все подключённые клиенты роутера с индивидуальными режимами: Прокси, Напрямую (Direct), Блокировка и Игровой режим (Gaming).
          </P>
        </SectionCard>
      )}

      {matches('traffic', 'трафик', 'график', 'соединения', 'direct', 'бс', 'vps') && (
        <SectionCard title="Раздел 9: График трафика и Соединения" badge="Мониторинг" icon="📈">
          <P>
            На Дашборде отображаются два независимых канала: 🟢 Direct (прямой трафик) и активный туннель (🔵 VPS или 🟣 БС).
            Детальные активные сессии доступны во вкладке «Соединения».
          </P>
        </SectionCard>
      )}

      {matches('dnsmode', 'dns', 'fake-ip', 'redir-host', 'adguard', '5353') && (
        <SectionCard title="Раздел 10: DNS-режимы (Fake-IP vs Redir-Host) и AdGuard" badge="DNS" icon="🧭">
          <FeatureList
            items={[
              {
                name: 'Fake-IP',
                desc: 'Роутер мгновенно возвращает виртуальный IP-адрес без ожидания внешнего DNS-ответа, ускоряя открытие сайтов.',
              },
              {
                name: 'Redir-Host',
                desc: 'Классический режим с реальными IP-адресами. Рекомендуется, если какие-либо устройства или игры несовместимы с Fake-IP.',
              },
              {
                name: 'AdGuard Home (53 → 5353)',
                desc: 'Переключатель AdGuard в шапке и на Дашборде автоматически синхронизирует правила iptables для фильтрации рекламы без ручной настройки.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('diagnostics-smart', 'диагностика', 'smart dns', 'пинг', 'проверка') && (
        <SectionCard title="Раздел 11: Диагностика и Smart DNS" badge="Проверка сети" icon="🩺">
          <P>
            Вкладка «Диагностика» проверяет доступность RCI роутера, состояние DNS, портов прокси и работу Smart DNS для консолей и Smart TV.
          </P>
        </SectionCard>
      )}

      {matches('rules-sim', 'правила', 'симулятор', 'маршрут', 'домен') && (
        <SectionCard title="Раздел 12: Правила и симулятор маршрутизации" badge="Проверка доменов" icon="⚖️">
          <P>
            Во вкладке «Правила» можно проверить любой домен или IP в симуляторе и сразу увидеть, через какой канал (Direct, VPS или БС) пойдёт запрос.
          </P>
        </SectionCard>
      )}

      {matches('taskmanager', 'диспетчер задач', 'процессы', 'swap', 'память', 'swappiness') && (
        <SectionCard title="Раздел 13: Диспетчер задач и Swap" badge="Система" icon="🧰">
          <FeatureList
            items={[
              {
                name: 'Диспетчер задач',
                desc: 'Показывает пользовательские процессы роутера (mihomo, xray, nfqws и др.). Системные потоки ядра скрыты по умолчанию для безопасности.',
              },
              {
                name: 'Файл подкачки (Swap)',
                desc: 'Создание Swap на USB-накопителе в 1 клик с щадящим режимом (swappiness=10) для предотвращения нехватки ОЗУ.',
              },
            ]}
          />
        </SectionCard>
      )}

      {matches('backups', 'бэкап', 'xkbak', 'пресеты', 'каталог') && (
        <SectionCard title="Раздел 14: Бэкапы (.xkbak) и Каталог пресетов" badge="Сохранность" icon="💾">
          <P>
            В разделе «Настройки» можно экспортировать полную резервную копию конфигурации в файл <K>.xkbak</K> и восстановить её на любом роутере, а также загрузить готовые пресеты доменов из каталога.
          </P>
        </SectionCard>
      )}

      {matches('lite', 'lite', 'облегчённый', 'лайт') && (
        <SectionCard title="Раздел 15: XKeen Route Lite" badge="Мини-режим" icon="🪶">
          <P>
            Облегчённый режим интерфейса для слабых устройств и быстрого доступа к основным переключателям без тяжёлых графиков.
          </P>
        </SectionCard>
      )}

      {matches('editor', 'редактор', 'config', 'yaml', 'json') && (
        <SectionCard title="Раздел 16: Редактор конфигураций" badge="Продвинутым" icon="📝">
          <P>
            Позволяет просматривать и редактировать <K>config.yaml</K> и <K>config.json</K> с подсветкой синтаксиса и поиском (<K>Ctrl/Cmd + F</K>).
          </P>
        </SectionCard>
      )}

      {matches('shortcuts', 'горячие клавиши', 'хоткеи', 'ctrl', 'alt', 'esc') && (
        <SectionCard title="Раздел 17: Горячие клавиши" badge="Продуктивность" icon="⌨️">
          <FeatureList
            items={[
              { name: 'Ctrl/Cmd + K', desc: 'Быстрая палитра команд и поиск по серверам/вкладкам.' },
              { name: 'Ctrl/Cmd + ,', desc: 'Быстрый переход во вкладку «Настройки».' },
              { name: 'Ctrl/Cmd + P', desc: 'Запуск пинга всех серверов.' },
              { name: 'Ctrl/Cmd + F', desc: 'Поиск текста внутри редактора конфигураций.' },
              { name: 'Ctrl/Cmd + S', desc: 'Сохранение изменений в редакторе или настройках.' },
              { name: 'Alt + R', desc: 'Обновление данных текущей вкладки.' },
              { name: 'Esc', desc: 'Закрытие открытых модальных окон и подсказок.' },
            ]}
          />
        </SectionCard>
      )}

      {matches('troubleshooting', 'вопросы', 'ошибки', 'не работает', 'помощь') && (
        <SectionCard title="Раздел 18: Частые вопросы и решение проблем" badge="FAQ" icon="❓">
          <FeatureList
            items={[
              {
                name: 'Не открывается сайт после включения прокси',
                desc: 'Проверьте активный сервер во вкладке «Серверы» и убедитесь, что домен добавлен в список проксирования в «Настройках».',
              },
              {
                name: 'Где хранится конфиг панели?',
                desc: <>Основной файл конфигурации расположен по пути <K>/opt/etc/xkeen-route/config.json</K>.</>,
              },
            ]}
          />
        </SectionCard>
      )}
    </div>
  )
}
