import { useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';
import { useTranslation } from 'react-i18next';
import {
  Alert,
  Button,
  Card,
  ConfigProvider,
  Empty,
  Form,
  Input,
  InputNumber,
  Layout,
  Modal,
  Popconfirm,
  Segmented,
  Select,
  Space,
  Statistic,
  Switch,
  Table,
  Tabs,
  Tag,
  Tooltip,
  Typography,
  message,
} from 'antd';
import type { ColumnsType } from 'antd/es/table';
import {
  DeleteOutlined,
  DownloadOutlined,
  GlobalOutlined,
  QuestionCircleOutlined,
  ReloadOutlined,
  SearchOutlined,
  SettingOutlined,
  TeamOutlined,
} from '@ant-design/icons';

import AppSidebar from '@/layouts/AppSidebar';
import { withBasePath } from '@/api/http-init';
import { useTheme } from '@/hooks/useTheme';
import { setMessageInstance } from '@/utils/messageBus';
import {
  useAuditDomainClients,
  useAuditSettings,
  useAuditSummary,
  useClearAudit,
  useUpdateAuditSettings,
} from '@/api/queries/useAudit';
import type {
  AuditClientStat,
  AuditDomainClientStat,
  AuditDomainStat,
} from '@/api/queries/useAudit';
import { useClientOptions } from '@/api/queries/useClientOptions';
import './AuditPage.css';

const SNIFFING_WARNING_DISMISSED_KEY = 'lumen-audit-sniffing-warning-dismissed';

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB'];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value.toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
}

function formatTimestamp(sec: number): string {
  if (!sec || sec <= 0) return '-';
  const d = new Date(sec * 1000);
  if (Number.isNaN(d.getTime())) return '-';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function renderClientIpList(
  ips: string[],
  fallbackIp: string,
  onSelectIp?: (ip: string) => void,
) {
  const list = ips && ips.length > 0 ? ips : fallbackIp ? [fallbackIp] : [];
  if (list.length === 0) return '-';
  const visible = list.slice(0, 3);
  const rest = list.slice(3);
  return (
    <Space size={[4, 4]} wrap>
      {visible.map((ip) => (
        <Tag
          key={ip}
          className="audit-ip-tag"
          style={onSelectIp ? { cursor: 'pointer' } : undefined}
          onClick={onSelectIp ? () => onSelectIp(ip) : undefined}
        >
          {ip}
        </Tag>
      ))}
      {rest.length > 0 ? (
        <Tooltip title={rest.join(', ')}>
          <Tag>+{rest.length}</Tag>
        </Tooltip>
      ) : null}
    </Space>
  );
}

export default function AuditPage() {
  const { t } = useTranslation();
  const { isDark, isUltra, antdThemeConfig } = useTheme();
  const [messageApi, messageContextHolder] = message.useMessage();
  const [searchParams, setSearchParams] = useSearchParams();

  useEffect(() => {
    setMessageInstance(messageApi);
  }, [messageApi]);

  const initialEmail = searchParams.get('email') || undefined;

  const [days, setDays] = useState<string>('7');
  const [groupBy, setGroupBy] = useState<'root' | 'host'>('root');
  const [includeIp, setIncludeIp] = useState<boolean>(false);
  const [selectedEmail, setSelectedEmail] = useState<string | undefined>(initialEmail);
  const [clientIpInput, setClientIpInput] = useState<string>('');
  const [clientIpQuery, setClientIpQuery] = useState<string>('');
  const [searchInput, setSearchInput] = useState<string>('');
  const [searchQuery, setSearchQuery] = useState<string>('');
  const [page, setPage] = useState<number>(1);
  const [pageSize, setPageSize] = useState<number>(50);
  const [activeTab, setActiveTab] = useState<string>('domains');

  const [settingsModalOpen, setSettingsModalOpen] = useState<boolean>(false);
  const [settingsForm] = Form.useForm<{
    retentionDays: number;
    ignoreIps: boolean;
    maxLogSizeMb: number;
  }>();

  const [inspectDomain, setInspectDomain] = useState<string | null>(null);
  const [inspectPage, setInspectPage] = useState<number>(1);
  const [sniffingAlertDismissed, setSniffingAlertDismissed] = useState<boolean>(() => {
    try {
      return localStorage.getItem(SNIFFING_WARNING_DISMISSED_KEY) === '1';
    } catch {
      return false;
    }
  });

  const handleDismissSniffingAlert = () => {
    setSniffingAlertDismissed(true);
    try {
      localStorage.setItem(SNIFFING_WARNING_DISMISSED_KEY, '1');
    } catch {}
  };

  // Sync URL ?email= when navigating from Clients page.
  useEffect(() => {
    const paramEmail = searchParams.get('email') || undefined;
    setSelectedEmail(paramEmail);
    setPage(1);
    if (paramEmail) {
      setActiveTab('domains');
    }
  }, [searchParams]);

  const handleSelectEmail = (email?: string) => {
    const normalized = email || undefined;
    setSelectedEmail(normalized);
    setPage(1);
    const next = new URLSearchParams(searchParams);
    if (normalized) {
      next.set('email', normalized);
    } else {
      next.delete('email');
    }
    setSearchParams(next, { replace: true });
  };

  const settingsQuery = useAuditSettings();
  const updateSettings = useUpdateAuditSettings();
  const clearAudit = useClearAudit();
  const clientOptionsQuery = useClientOptions();

  const handleFilterByIp = (ip: string) => {
    setClientIpInput(ip);
    setClientIpQuery(ip);
    setPage(1);
    setActiveTab('domains');
  };

  const summaryParams = useMemo(
    () => ({
      days,
      groupBy,
      includeIp,
      email: selectedEmail,
      clientIp: clientIpQuery || undefined,
      q: searchQuery || undefined,
      page,
      pageSize,
    }),
    [days, groupBy, includeIp, selectedEmail, clientIpQuery, searchQuery, page, pageSize],
  );
  const summaryQuery = useAuditSummary(summaryParams);

  const domainClientsQuery = useAuditDomainClients(
    {
      domain: inspectDomain || '',
      days,
      groupBy,
      includeIp: true,
      page: inspectPage,
      pageSize: 50,
    },
    !!inspectDomain,
  );

  const clientSelectOptions = useMemo(() => {
    const seen = new Set<string>();
    const options: { label: string; value: string }[] = [];
    for (const email of clientOptionsQuery.data ?? []) {
      if (email && !seen.has(email)) {
        seen.add(email);
        options.push({ label: email, value: email });
      }
    }
    for (const c of summaryQuery.data?.clients ?? []) {
      if (c.email && !seen.has(c.email)) {
        seen.add(c.email);
        options.push({ label: c.email, value: c.email });
      }
    }
    if (selectedEmail && !seen.has(selectedEmail)) {
      options.push({ label: selectedEmail, value: selectedEmail });
    }
    return options;
  }, [clientOptionsQuery.data, summaryQuery.data?.clients, selectedEmail]);

  const handleToggleEnabled = async (checked: boolean) => {
    try {
      await updateSettings.mutateAsync({ enabled: checked });
      messageApi.success(
        checked ? t('pages.audit.enabledToast') : t('pages.audit.disabledToast'),
      );
    } catch (err) {
      messageApi.error((err as Error).message || t('somethingWentWrong'));
    }
  };

  const openSettingsModal = () => {
    settingsForm.setFieldsValue({
      retentionDays: settingsQuery.data?.retentionDays ?? 30,
      ignoreIps: settingsQuery.data?.ignoreIps ?? false,
      maxLogSizeMb: settingsQuery.data?.maxLogSizeMb ?? 20,
    });
    setSettingsModalOpen(true);
  };

  const handleSaveSettings = async () => {
    try {
      const values = await settingsForm.validateFields();
      await updateSettings.mutateAsync({
        retentionDays: values.retentionDays,
        ignoreIps: values.ignoreIps,
        maxLogSizeMb: values.maxLogSizeMb,
      });
      setSettingsModalOpen(false);
      messageApi.success(t('pages.audit.settingsSaved'));
    } catch (err) {
      if (err && typeof err === 'object' && 'errorFields' in err) return;
      messageApi.error((err as Error).message || t('somethingWentWrong'));
    }
  };

  const handleClear = async () => {
    try {
      const res = await clearAudit.mutateAsync({ email: selectedEmail });
      messageApi.success(t('pages.audit.clearedToast', { count: res.deleted }));
    } catch (err) {
      messageApi.error((err as Error).message || t('somethingWentWrong'));
    }
  };

  const handleRefresh = () => {
    void settingsQuery.refetch();
    void summaryQuery.refetch();
  };

  const handleExportCsv = () => {
    const params = new URLSearchParams();
    params.set('days', days);
    params.set('groupBy', groupBy);
    params.set('includeIp', String(includeIp));
    if (selectedEmail) params.set('email', selectedEmail);
    if (clientIpQuery) params.set('clientIp', clientIpQuery);
    if (searchQuery) params.set('q', searchQuery);
    const url = withBasePath(`/api/audit/export?${params.toString()}`);
    const a = document.createElement('a');
    a.href = url;
    a.download = '';
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
  };

  const domainColumns: ColumnsType<AuditDomainStat> = [
    {
      title: t('pages.audit.columns.domain'),
      dataIndex: 'domain',
      key: 'domain',
      render: (domain: string, record) => (
        <span className="audit-domain-cell">
          <span>{domain}</span>
          {record.isIp ? <Tag color="default">IP</Tag> : null}
        </span>
      ),
    },
    {
      title: selectedEmail
        ? t('pages.audit.columns.clientIp')
        : t('pages.audit.columns.lastClientIp'),
      dataIndex: 'lastClientIp',
      key: 'lastClientIp',
      width: 220,
      render: (ip: string, record) =>
        ip ? (
          <Space size={4} wrap>
            <Tooltip title={t('pages.audit.clickToFilterIp')}>
              <Tag
                className="audit-ip-tag"
                style={{ cursor: 'pointer' }}
                onClick={() => handleFilterByIp(ip)}
              >
                {ip}
              </Tag>
            </Tooltip>
            {!selectedEmail && record.lastClientEmail ? (
              <Typography.Text type="secondary" style={{ fontSize: 12 }}>
                ({record.lastClientEmail})
              </Typography.Text>
            ) : null}
          </Space>
        ) : (
          '-'
        ),
    },
    {
      title: (
        <Space size={4}>
          <span>{t('pages.audit.columns.hits')}</span>
          <Tooltip title={t('pages.audit.hitsTooltip')}>
            <QuestionCircleOutlined style={{ opacity: 0.65 }} />
          </Tooltip>
        </Space>
      ),
      dataIndex: 'hits',
      key: 'hits',
      width: 130,
      align: 'right',
      render: (hits: number) => hits.toLocaleString(),
    },
    {
      title: t('pages.audit.columns.clientCount'),
      dataIndex: 'clientCount',
      key: 'clientCount',
      width: 130,
      align: 'right',
      render: (count: number, record) => (
        <Button
          type="link"
          size="small"
          onClick={() => {
            setInspectDomain(record.domain);
            setInspectPage(1);
          }}
        >
          {count}
        </Button>
      ),
    },
    {
      title: t('pages.audit.columns.lastSeen'),
      dataIndex: 'lastSeen',
      key: 'lastSeen',
      width: 185,
      render: (ts: number) => formatTimestamp(ts),
    },
  ];

  const clientColumns: ColumnsType<AuditClientStat> = [
    {
      title: t('pages.audit.columns.client'),
      dataIndex: 'email',
      key: 'email',
      render: (email: string) => <Typography.Text strong>{email}</Typography.Text>,
    },
    {
      title: t('pages.audit.columns.clientIp'),
      dataIndex: 'clientIps',
      key: 'clientIps',
      width: 240,
      render: (ips: string[], record) =>
        renderClientIpList(ips, record.lastClientIp, handleFilterByIp),
    },
    {
      title: t('pages.audit.columns.hits'),
      dataIndex: 'hits',
      key: 'hits',
      width: 120,
      align: 'right',
      render: (hits: number) => hits.toLocaleString(),
    },
    {
      title: t('pages.audit.columns.uniqueDomains'),
      dataIndex: 'uniqueDomains',
      key: 'uniqueDomains',
      width: 130,
      align: 'right',
      render: (count: number) => count.toLocaleString(),
    },
    {
      title: t('pages.audit.columns.lastSeen'),
      dataIndex: 'lastSeen',
      key: 'lastSeen',
      width: 185,
      render: (ts: number) => formatTimestamp(ts),
    },
    {
      title: t('pages.audit.columns.action'),
      key: 'action',
      width: 130,
      render: (_v, record) => (
        <Button
          type="link"
          size="small"
          onClick={() => {
            handleSelectEmail(record.email);
            setActiveTab('domains');
          }}
        >
          {t('pages.audit.viewSites')}
        </Button>
      ),
    },
  ];

  const inspectColumns: ColumnsType<AuditDomainClientStat> = [
    {
      title: t('pages.audit.columns.client'),
      dataIndex: 'email',
      key: 'email',
      render: (email: string) => (
        <Button
          type="link"
          size="small"
          style={{ padding: 0 }}
          onClick={() => {
            setInspectDomain(null);
            handleSelectEmail(email);
            setActiveTab('domains');
          }}
        >
          {email}
        </Button>
      ),
    },
    {
      title: t('pages.audit.columns.clientIp'),
      dataIndex: 'lastClientIp',
      key: 'lastClientIp',
      width: 165,
      render: (ip: string) =>
        ip ? <Tag className="audit-ip-tag">{ip}</Tag> : '-',
    },
    {
      title: t('pages.audit.columns.hits'),
      dataIndex: 'hits',
      key: 'hits',
      width: 110,
      align: 'right',
      render: (hits: number) => hits.toLocaleString(),
    },
    {
      title: t('pages.audit.columns.lastSeen'),
      dataIndex: 'lastSeen',
      key: 'lastSeen',
      width: 175,
      render: (ts: number) => formatTimestamp(ts),
    },
  ];

  const settings = settingsQuery.data;
  const totals = summaryQuery.data?.totals ?? {
    totalHits: 0,
    uniqueDomains: 0,
    activeClients: 0,
  };
  const sniffingDisabled = settings?.sniffingDisabledInbounds ?? [];
  const pageClass = isDark ? (isUltra ? 'ultra-dark' : 'dark') : '';

  return (
    <ConfigProvider theme={antdThemeConfig}>
      {messageContextHolder}
      <Layout className={pageClass}>
        <AppSidebar />
        <Layout className="content-shell">
          <Layout.Content id="content-layout" className="content-area">
            <div className="audit-page">
              <Card className="audit-header-card">
                <div className="audit-header-row">
                  <div className="audit-header-title">
                    <GlobalOutlined style={{ fontSize: 20 }} />
                    <h2>{t('pages.audit.title')}</h2>
                    <Switch
                      checked={Boolean(settings?.enabled)}
                      loading={settingsQuery.isLoading || updateSettings.isPending}
                      checkedChildren={t('enabled')}
                      unCheckedChildren={t('disabled')}
                      onChange={handleToggleEnabled}
                    />
                    {settings?.enabled ? (
                      <Tooltip title={settings.logPath}>
                        <Tag color="blue">
                          {settings.logManaged
                            ? t('pages.audit.managedLog')
                            : t('pages.audit.customLog')}
                          {' · '}
                          {formatBytes(settings.logSizeBytes)} / {settings.maxLogSizeMb} MB
                        </Tag>
                      </Tooltip>
                    ) : (
                      <Tag>{t('pages.audit.pausedTag')}</Tag>
                    )}
                  </div>
                  <Space wrap>
                    <Button icon={<DownloadOutlined />} onClick={handleExportCsv}>
                      {t('pages.audit.exportBtn')}
                    </Button>
                    <Button icon={<SettingOutlined />} onClick={openSettingsModal}>
                      {t('pages.audit.settingsBtn')}
                    </Button>
                    <Popconfirm
                      title={
                        selectedEmail
                          ? t('pages.audit.clearClientConfirm', { email: selectedEmail })
                          : t('pages.audit.clearAllConfirm')
                      }
                      onConfirm={handleClear}
                      okButtonProps={{ danger: true }}
                    >
                      <Button danger icon={<DeleteOutlined />} loading={clearAudit.isPending}>
                        {selectedEmail
                          ? t('pages.audit.clearClientBtn')
                          : t('pages.audit.clearAllBtn')}
                      </Button>
                    </Popconfirm>
                    <Button
                      icon={<ReloadOutlined />}
                      loading={summaryQuery.isFetching}
                      onClick={handleRefresh}
                    >
                      {t('refresh')}
                    </Button>
                  </Space>
                </div>
              </Card>

              {settings && !settings.enabled ? (
                <Alert type="info" showIcon message={t('pages.audit.disabledHint')} />
              ) : null}

              {settings?.enabled && sniffingDisabled.length > 0 && !sniffingAlertDismissed ? (
                <Alert
                  type="warning"
                  showIcon
                  closable={{ onClose: handleDismissSniffingAlert }}
                  message={t('pages.audit.sniffingWarningTitle')}
                  description={t('pages.audit.sniffingWarningDesc', {
                    inbounds: sniffingDisabled
                      .map((i) => i.remark || i.tag || `#${i.id}`)
                      .join(', '),
                  })}
                />
              ) : null}

              <div className="audit-stat-grid">
                <Card size="small">
                  <Statistic
                    title={
                      <Space size={4}>
                        <span>{t('pages.audit.stats.totalHits')}</span>
                        <Tooltip title={t('pages.audit.hitsTooltip')}>
                          <QuestionCircleOutlined style={{ opacity: 0.65 }} />
                        </Tooltip>
                      </Space>
                    }
                    value={totals.totalHits}
                  />
                </Card>
                <Card size="small">
                  <Statistic
                    title={t('pages.audit.stats.uniqueDomains')}
                    value={totals.uniqueDomains}
                  />
                </Card>
                <Card size="small">
                  <Statistic
                    title={t('pages.audit.stats.activeClients')}
                    value={totals.activeClients}
                  />
                </Card>
              </div>

              <Card>
                <div className="audit-filters-bar" style={{ marginBottom: 16 }}>
                  <Segmented
                    value={days}
                    onChange={(val) => {
                      setDays(String(val));
                      setPage(1);
                    }}
                    options={[
                      { label: t('pages.audit.range.today'), value: '1' },
                      { label: t('pages.audit.range.7d'), value: '7' },
                      { label: t('pages.audit.range.30d'), value: '30' },
                      { label: t('pages.audit.range.all'), value: 'all' },
                    ]}
                  />
                  <Segmented
                    value={groupBy}
                    onChange={(val) => {
                      setGroupBy(val as 'root' | 'host');
                      setPage(1);
                    }}
                    options={[
                      { label: t('pages.audit.groupBy.root'), value: 'root' },
                      { label: t('pages.audit.groupBy.host'), value: 'host' },
                    ]}
                  />
                  <Select
                    allowClear
                    showSearch
                    style={{ minWidth: 200 }}
                    placeholder={t('pages.audit.filterClientPlaceholder')}
                    value={selectedEmail}
                    onChange={(val) => handleSelectEmail(val)}
                    options={clientSelectOptions}
                    optionFilterProp="label"
                  />
                  <Input
                    allowClear
                    style={{ width: 190 }}
                    prefix={<SearchOutlined />}
                    placeholder={t('pages.audit.filterClientIpPlaceholder')}
                    value={clientIpInput}
                    onChange={(e) => {
                      const v = e.target.value;
                      setClientIpInput(v);
                      if (v === '') {
                        setClientIpQuery('');
                        setPage(1);
                      }
                    }}
                    onPressEnter={() => {
                      setClientIpQuery(clientIpInput.trim());
                      setPage(1);
                    }}
                  />
                  <Input
                    allowClear
                    style={{ width: 220 }}
                    prefix={<SearchOutlined />}
                    placeholder={t('pages.audit.searchDomainPlaceholder')}
                    value={searchInput}
                    onChange={(e) => {
                      const v = e.target.value;
                      setSearchInput(v);
                      if (v === '') {
                        setSearchQuery('');
                        setPage(1);
                      }
                    }}
                    onPressEnter={() => {
                      setSearchQuery(searchInput.trim());
                      setPage(1);
                    }}
                  />
                  <Space size={6}>
                    <Switch
                      size="small"
                      checked={includeIp}
                      onChange={(checked) => {
                        setIncludeIp(checked);
                        setPage(1);
                      }}
                    />
                    <span>{t('pages.audit.includeIp')}</span>
                  </Space>
                </div>

                <Tabs
                  activeKey={activeTab}
                  onChange={setActiveTab}
                  items={[
                    {
                      key: 'domains',
                      label: (
                        <span>
                          <GlobalOutlined /> {t('pages.audit.tabs.domains')}
                        </span>
                      ),
                      children: (
                        <Table<AuditDomainStat>
                          rowKey={(r) => `${r.domain}-${r.isIp ? 'ip' : 'dom'}`}
                          columns={domainColumns}
                          dataSource={summaryQuery.data?.domains.items ?? []}
                          loading={summaryQuery.isLoading || summaryQuery.isFetching}
                          size="middle"
                          scroll={{ x: 760 }}
                          locale={{ emptyText: <Empty description={t('pages.audit.empty')} /> }}
                          pagination={{
                            current: page,
                            pageSize,
                            total: summaryQuery.data?.domains.total ?? 0,
                            showSizeChanger: true,
                            pageSizeOptions: ['20', '50', '100', '200'],
                            onChange: (nextPage, nextSize) => {
                              setPage(nextPage);
                              setPageSize(nextSize);
                            },
                          }}
                        />
                      ),
                    },
                    {
                      key: 'clients',
                      label: (
                        <span>
                          <TeamOutlined /> {t('pages.audit.tabs.clients')}
                        </span>
                      ),
                      children: (
                        <Table<AuditClientStat>
                          rowKey="email"
                          columns={clientColumns}
                          dataSource={summaryQuery.data?.clients ?? []}
                          loading={summaryQuery.isLoading || summaryQuery.isFetching}
                          size="middle"
                          scroll={{ x: 860 }}
                          locale={{ emptyText: <Empty description={t('pages.audit.empty')} /> }}
                          pagination={{
                            pageSize: 25,
                            showSizeChanger: true,
                          }}
                        />
                      ),
                    },
                  ]}
                />
              </Card>

              <Modal
                title={t('pages.audit.settingsModalTitle')}
                open={settingsModalOpen}
                onOk={handleSaveSettings}
                onCancel={() => setSettingsModalOpen(false)}
                confirmLoading={updateSettings.isPending}
              >
                <Form form={settingsForm} layout="vertical">
                  <Form.Item
                    name="retentionDays"
                    label={t('pages.audit.retentionDaysLabel')}
                    extra={t('pages.audit.retentionDaysHelp')}
                    rules={[{ required: true }]}
                  >
                    <InputNumber min={1} max={365} style={{ width: '100%' }} />
                  </Form.Item>
                  <Form.Item
                    name="maxLogSizeMb"
                    label={t('pages.audit.maxLogSizeMbLabel')}
                    extra={t('pages.audit.maxLogSizeMbHelp')}
                    rules={[{ required: true }]}
                  >
                    <InputNumber min={1} max={10240} addonAfter="MB" style={{ width: '100%' }} />
                  </Form.Item>
                  <Form.Item
                    name="ignoreIps"
                    label={t('pages.audit.ignoreIpsLabel')}
                    extra={t('pages.audit.ignoreIpsHelp')}
                    valuePropName="checked"
                  >
                    <Switch />
                  </Form.Item>
                  {settings ? (
                    <div className="audit-log-meta">
                      <div>
                        {t('pages.audit.logPathLabel')}: <code>{settings.logPath}</code>
                      </div>
                      <div>
                        {t('pages.audit.logSizeLabel')}: {formatBytes(settings.logSizeBytes)}
                      </div>
                    </div>
                  ) : null}
                </Form>
              </Modal>

              <Modal
                title={
                  inspectDomain
                    ? t('pages.audit.domainClientsTitle', { domain: inspectDomain })
                    : ''
                }
                open={!!inspectDomain}
                onCancel={() => setInspectDomain(null)}
                footer={null}
                width={720}
              >
                <Table<AuditDomainClientStat>
                  rowKey="email"
                  columns={inspectColumns}
                  dataSource={domainClientsQuery.data?.items ?? []}
                  loading={domainClientsQuery.isLoading || domainClientsQuery.isFetching}
                  size="small"
                  pagination={{
                    current: inspectPage,
                    pageSize: 50,
                    total: domainClientsQuery.data?.total ?? 0,
                    onChange: (p) => setInspectPage(p),
                  }}
                />
              </Modal>
            </div>
          </Layout.Content>
        </Layout>
      </Layout>
    </ConfigProvider>
  );
}
