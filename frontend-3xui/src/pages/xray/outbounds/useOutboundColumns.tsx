import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { Button, Dropdown, Switch, Tag, Tooltip } from 'antd';
import {
  RetweetOutlined,
  MoreOutlined,
  EditOutlined,
  DeleteOutlined,
  VerticalAlignTopOutlined,
  ThunderboltOutlined,
  LoadingOutlined,
  ArrowUpOutlined,
  ArrowDownOutlined,
  HistoryOutlined,
} from '@ant-design/icons';
import type { ColumnsType } from 'antd/es/table';

import { SizeFormatter } from '@/utils';
import { isOutboundProtocol, OutboundProtocols as Protocols } from '@/schemas/primitives';
import type {
  OutboundTestMode,
  OutboundTestState,
  OutboundTrafficRow,
} from '@/hooks/useXraySetting';

import type { OutboundRow } from './outbounds-tab-types';
import TestResultPopover from './TestResultPopover';
import {
  effectiveTestMode,
  isOutboundOverQuota,
  isTesting,
  isUntestable,
  outboundAddresses,
  showSecurity,
  testModeLabel,
  testResult,
  trafficFor,
} from './outbounds-tab-helpers';

interface OutboundColumnsParams {
  testMode: OutboundTestMode;
  rows: OutboundRow[];
  outboundsTraffic: OutboundTrafficRow[];
  outboundTestStates: Record<number, OutboundTestState>;
  openEdit: (idx: number) => void;
  setFirst: (idx: number) => void;
  moveUp: (idx: number) => void;
  moveDown: (idx: number) => void;
  confirmDelete: (idx: number) => void;
  onResetTraffic: (tag: string) => void;
  onToggleEnable: (tag: string, enabled: boolean) => void;
  onOpenLimitModal: (tag: string, currentTotal: number) => void;
  onOpenHistoryModal: (tag: string) => void;
  onTest: (index: number, mode: string) => void;
}

export function useOutboundColumns({
  testMode,
  rows,
  outboundsTraffic,
  outboundTestStates,
  openEdit,
  setFirst,
  moveUp,
  moveDown,
  confirmDelete,
  onResetTraffic,
  onToggleEnable,
  onOpenLimitModal,
  onOpenHistoryModal,
  onTest,
}: OutboundColumnsParams): ColumnsType<OutboundRow> {
  const { t } = useTranslation();
  return useMemo(
    () => [
      {
        title: '#',
        key: 'action',
        align: 'center',
        width: 100,
        render: (_v, _record, index) => (
          <div className="action-cell">
            <span className="row-index">{index + 1}</span>
            <div className="action-buttons">
              <Button
                shape="circle"
                size="small"
                icon={<EditOutlined aria-hidden />}
                aria-label={t('edit')}
                onClick={() => openEdit(index)}
              />
              <Dropdown
                trigger={['click']}
                menu={{
                  items: [
                    ...(index > 0
                      ? [
                          {
                            key: 'top',
                            label: (
                              <>
                                <VerticalAlignTopOutlined aria-hidden />{' '}
                                {t('pages.xray.outbound.moveToTop')}
                              </>
                            ),
                            onClick: () => setFirst(index),
                          },
                        ]
                      : []),
                    {
                      key: 'up',
                      label: (
                        <>
                          <ArrowUpOutlined aria-hidden /> {t('pages.inbounds.form.moveUp')}
                        </>
                      ),
                      disabled: index === 0,
                      onClick: () => moveUp(index),
                    },
                    {
                      key: 'down',
                      label: (
                        <>
                          <ArrowDownOutlined aria-hidden /> {t('pages.inbounds.form.moveDown')}
                        </>
                      ),
                      disabled: index === rows.length - 1,
                      onClick: () => moveDown(index),
                    },
                    {
                      key: 'history',
                      label: (
                        <>
                          <HistoryOutlined aria-hidden />{' '}
                          {t('pages.xray.outbound.trafficHistory')}
                        </>
                      ),
                      onClick: () => onOpenHistoryModal(rows[index].tag || ''),
                    },
                    {
                      key: 'reset',
                      label: (
                        <>
                          <RetweetOutlined aria-hidden /> {t('pages.inbounds.resetTraffic')}
                        </>
                      ),
                      onClick: () => onResetTraffic(rows[index].tag || ''),
                    },
                    {
                      key: 'del',
                      danger: true,
                      label: (
                        <>
                          <DeleteOutlined aria-hidden /> {t('delete')}
                        </>
                      ),
                      onClick: () => confirmDelete(index),
                    },
                  ],
                }}
              >
                <Button
                  shape="circle"
                  size="small"
                  icon={<MoreOutlined aria-hidden />}
                  aria-label={t('more')}
                />
              </Dropdown>
            </div>
          </div>
        ),
      },
      {
        title: t('enable'),
        key: 'enabled',
        align: 'center',
        width: 72,
        render: (_v, record) => {
          const tr = trafficFor(outboundsTraffic, record);
          return (
            <Switch
              size="small"
              aria-label={t('enable')}
              checked={tr.enabled}
              disabled={!record.tag}
              onChange={(checked) => onToggleEnable(record.tag || '', checked)}
            />
          );
        },
      },
      {
        title: t('pages.xray.outbound.tag'),
        key: 'identity',
        align: 'left',
        render: (_v, record) => {
          const tr = trafficFor(outboundsTraffic, record);
          return (
            <div className={`identity-cell${tr.enabled ? '' : ' outbound-disabled'}`}>
              <Tooltip title={record.tag}>
                <span className="tag-name">{record.tag}</span>
              </Tooltip>
              <div className="protocol-line">
                {!tr.enabled && <Tag color="default">{t('disabled')}</Tag>}
                <Tag color="green">{record.protocol}</Tag>
                {[Protocols.VMess, Protocols.VLESS, Protocols.Trojan, Protocols.Shadowsocks].some(
                  (id) => isOutboundProtocol(record, id),
                ) && (
                  <>
                    <Tag>{record.streamSettings?.network}</Tag>
                    {showSecurity(record.streamSettings?.security) && (
                      <Tag color="purple">{record.streamSettings?.security}</Tag>
                    )}
                  </>
                )}
              </div>
            </div>
          );
        },
      },
      {
        title: t('pages.inbounds.address'),
        key: 'address',
        align: 'left',
        render: (_v, record) => {
          const addrs = outboundAddresses(record);
          return (
            <div className="address-list">
              {addrs.length === 0 ? (
                <span className="empty">—</span>
              ) : (
                addrs.map((addr) => (
                  <Tooltip key={addr} title={addr}>
                    <span className="address-pill">{addr}</span>
                  </Tooltip>
                ))
              )}
            </div>
          );
        },
      },
      {
        title: t('pages.inbounds.traffic'),
        key: 'traffic',
        align: 'left',
        width: 190,
        render: (_v, record) => {
          const tr = trafficFor(outboundsTraffic, record);
          return (
            <>
              <span className="traffic-up">↑ {SizeFormatter.sizeFormat(tr.up)}</span>
              <span className="traffic-sep" />
              <span className="traffic-down">↓ {SizeFormatter.sizeFormat(tr.down)}</span>
            </>
          );
        },
      },
      {
        title: t('pages.xray.outbound.monthlyTotalColumn'),
        key: 'monthlyTotal',
        align: 'left',
        width: 130,
        render: (_v, record) => {
          const tr = trafficFor(outboundsTraffic, record);
          const over = isOutboundOverQuota(tr);
          const label = tr.total > 0 ? SizeFormatter.sizeFormat(tr.total) : t('unlimited');
          return (
            <Tooltip title={t('pages.xray.outbound.setTotalTraffic')}>
              <Button
                type="link"
                size="small"
                disabled={!record.tag}
                className={`traffic-limit-btn${over ? ' is-over' : ''}`}
                onClick={() => onOpenLimitModal(record.tag || '', tr.total)}
              >
                {label}
              </Button>
            </Tooltip>
          );
        },
      },
      {
        title: t('pages.nodes.latency'),
        key: 'testResult',
        align: 'left',
        width: 140,
        render: (_v, record) => {
          const r = testResult(outboundTestStates, record.key);
          if (!r)
            return isTesting(outboundTestStates, record.key) ? (
              <LoadingOutlined aria-label={t('loading')} />
            ) : (
              <span className="empty">—</span>
            );
          return <TestResultPopover result={r} />;
        },
      },
      {
        title: t('check'),
        key: 'test',
        align: 'center',
        width: 80,
        render: (_v, record) => (
          <Tooltip
            title={`${t('check')} (${testModeLabel(effectiveTestMode(record, testMode), t)})`}
          >
            <Button
              type="primary"
              shape="circle"
              loading={isTesting(outboundTestStates, record.key)}
              disabled={isUntestable(record) || isTesting(outboundTestStates, record.key)}
              icon={<ThunderboltOutlined aria-hidden />}
              aria-label={t('check')}
              onClick={() => onTest(record.key, testMode)}
            />
          </Tooltip>
        ),
      },
    ],
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [t, testMode, rows, outboundTestStates, outboundsTraffic],
  );
}
