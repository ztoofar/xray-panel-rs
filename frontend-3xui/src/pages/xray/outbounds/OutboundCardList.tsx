import { useTranslation } from 'react-i18next';
import { Button, Dropdown, Space, Switch, Tag, Tooltip } from 'antd';
import {
  RetweetOutlined,
  MoreOutlined,
  EditOutlined,
  DeleteOutlined,
  VerticalAlignTopOutlined,
  ThunderboltOutlined,
  LoadingOutlined,
  ExportOutlined,
  HistoryOutlined,
} from '@ant-design/icons';

import { SizeFormatter } from '@/utils';
import { OutboundProtocols as Protocols } from '@/schemas/primitives';
import type {
  OutboundTestMode,
  OutboundTestState,
  OutboundTrafficRow,
} from '@/hooks/useXraySetting';

import type { OutboundRow } from './outbounds-tab-types';
import TestResultPopover from './TestResultPopover';
import {
  isOutboundOverQuota,
  isTesting,
  isUntestable,
  outboundAddresses,
  showSecurity,
  testResult,
  trafficFor,
} from './outbounds-tab-helpers';

interface OutboundCardListProps {
  rows: OutboundRow[];
  testMode: OutboundTestMode;
  outboundsTraffic: OutboundTrafficRow[];
  outboundTestStates: Record<number, OutboundTestState>;
  setFirst: (idx: number) => void;
  openEdit: (idx: number) => void;
  onResetTraffic: (tag: string) => void;
  onToggleEnable: (tag: string, enabled: boolean) => void;
  onOpenLimitModal: (tag: string, currentTotal: number) => void;
  onOpenHistoryModal: (tag: string) => void;
  confirmDelete: (idx: number) => void;
  onTest: (index: number, mode: string) => void;
}

export default function OutboundCardList({
  rows,
  testMode,
  outboundsTraffic,
  outboundTestStates,
  setFirst,
  openEdit,
  onResetTraffic,
  onToggleEnable,
  onOpenLimitModal,
  onOpenHistoryModal,
  confirmDelete,
  onTest,
}: OutboundCardListProps) {
  const { t } = useTranslation();

  if (rows.length === 0) {
    return (
      <div className="card-empty">
        <ExportOutlined style={{ fontSize: 32, marginBottom: 8 }} aria-hidden="true" />
        <div>{t('noData')}</div>
      </div>
    );
  }
  return (
    <>
      {rows.map((record, index) => {
        const tr = trafficFor(outboundsTraffic, record);
        const over = isOutboundOverQuota(tr);
        return (
          <div
            key={record.key}
            className={`outbound-card${tr.enabled ? '' : ' outbound-disabled'}`}
          >
            <div className="card-head">
              <div className="card-identity">
                <span className="card-num">{index + 1}</span>
                <Tooltip title={record.tag}>
                  <span className="tag-name">{record.tag}</span>
                </Tooltip>
                {!tr.enabled && <Tag color="default">{t('disabled')}</Tag>}
                <Tag color="green">{record.protocol}</Tag>
                {[Protocols.VMess, Protocols.VLESS, Protocols.Trojan, Protocols.Shadowsocks].includes(
                  record.protocol as never,
                ) && (
                  <>
                    <Tag>{record.streamSettings?.network}</Tag>
                    {showSecurity(record.streamSettings?.security) && (
                      <Tag color="purple">{record.streamSettings?.security}</Tag>
                    )}
                  </>
                )}
              </div>
              <Space size="small">
                <Switch
                  size="small"
                  aria-label={t('enable')}
                  checked={tr.enabled}
                  disabled={!record.tag}
                  onChange={(checked) => onToggleEnable(record.tag || '', checked)}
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
                        key: 'edit',
                        label: (
                          <>
                            <EditOutlined aria-hidden /> {t('edit')}
                          </>
                        ),
                        onClick: () => openEdit(index),
                      },
                      {
                        key: 'history',
                        label: (
                          <>
                            <HistoryOutlined aria-hidden />{' '}
                            {t('pages.xray.outbound.trafficHistory')}
                          </>
                        ),
                        onClick: () => onOpenHistoryModal(record.tag || ''),
                      },
                      {
                        key: 'reset',
                        label: (
                          <>
                            <RetweetOutlined aria-hidden /> {t('pages.inbounds.resetTraffic')}
                          </>
                        ),
                        onClick: () => onResetTraffic(record.tag || ''),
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
              </Space>
            </div>
            {outboundAddresses(record).length > 0 && (
              <div className="address-list">
                {outboundAddresses(record).map((addr) => (
                  <Tooltip key={addr} title={addr}>
                    <span className="address-pill">{addr}</span>
                  </Tooltip>
                ))}
              </div>
            )}
            <div className="card-foot">
              <span className="traffic-up">↑ {SizeFormatter.sizeFormat(tr.up)}</span>
              <span className="traffic-sep" />
              <span className="traffic-down">↓ {SizeFormatter.sizeFormat(tr.down)}</span>
              <Tooltip title={t('pages.xray.outbound.setTotalTraffic')}>
                <Button
                  type="link"
                  size="small"
                  disabled={!record.tag}
                  className={`traffic-limit-btn${over ? ' is-over' : ''}`}
                  onClick={() => onOpenLimitModal(record.tag || '', tr.total)}
                >
                  {t('pages.xray.outbound.monthlyTotalColumn')}:{' '}
                  {tr.total > 0 ? SizeFormatter.sizeFormat(tr.total) : t('unlimited')}
                </Button>
              </Tooltip>
              <span className="card-test">
                {testResult(outboundTestStates, record.key) ? (
                  <TestResultPopover result={testResult(outboundTestStates, record.key)!} />
                ) : isTesting(outboundTestStates, record.key) ? (
                  <LoadingOutlined aria-hidden />
                ) : null}
                <Button
                  type="primary"
                  shape="circle"
                  size="small"
                  loading={isTesting(outboundTestStates, record.key)}
                  disabled={isUntestable(record) || isTesting(outboundTestStates, record.key)}
                  icon={<ThunderboltOutlined aria-hidden />}
                  aria-label={t('check')}
                  onClick={() => onTest(record.key, testMode)}
                />
              </span>
            </div>
          </div>
        );
      })}
    </>
  );
}
