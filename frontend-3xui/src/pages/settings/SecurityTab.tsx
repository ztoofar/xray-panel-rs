import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Alert, Button, Divider, Input, QRCode, Space, Tag, Typography, message } from 'antd';

import { HttpUtil } from '@/utils';
import { SettingListItem } from '@/components/ui';
import './SecurityTab.css';

interface ApiMsg<T = unknown> {
  success?: boolean;
  msg?: string;
  obj?: T;
}

interface TwoFactorStatus {
  enabled: boolean;
  disabledByEnv: boolean;
}

interface TwoFactorSetup {
  secret: string;
  uri: string;
  username: string;
}

export default function SecurityTab() {
  const { t } = useTranslation();
  const [messageApi, messageContextHolder] = message.useMessage();
  const [user, setUser] = useState({
    oldUsername: '',
    oldPassword: '',
    newUsername: '',
    newPassword: '',
  });
  const [updating, setUpdating] = useState(false);

  const [tfaStatus, setTfaStatus] = useState<TwoFactorStatus>({
    enabled: false,
    disabledByEnv: false,
  });
  const [tfaSetup, setTfaSetup] = useState<TwoFactorSetup | null>(null);
  const [tfaPassword, setTfaPassword] = useState('');
  const [tfaCode, setTfaCode] = useState('');
  const [tfaLoading, setTfaLoading] = useState(false);

  const load2faStatus = useCallback(async () => {
    const msg = (await HttpUtil.get('/panel/api/setting/2fa/status', undefined, {
      silent: true,
    })) as ApiMsg<TwoFactorStatus>;
    if (msg?.success && msg.obj) {
      setTfaStatus(msg.obj);
    }
  }, []);

  useEffect(() => {
    void load2faStatus();
  }, [load2faStatus]);

  function updateUserField<K extends keyof typeof user>(key: K, value: string) {
    setUser((prev) => ({ ...prev, [key]: value }));
  }

  const sendUpdateUser = useCallback(async () => {
    setUpdating(true);
    try {
      const msg = (await HttpUtil.post('/panel/api/setting/updateUser', user, {
        silent: true,
      })) as ApiMsg;
      if (msg?.success) {
        messageApi.success(msg.msg || t('pages.settings.userUpdated', { defaultValue: '账号凭据已更新' }));
        await HttpUtil.post('/logout', undefined, { silent: true });
        window.location.replace(window.X_UI_BASE_PATH || '/');
      } else if (msg?.msg) {
        messageApi.error(msg.msg);
      }
    } finally {
      setUpdating(false);
    }
  }, [user, messageApi, t]);

  const startSetup2fa = useCallback(async () => {
    setTfaLoading(true);
    try {
      const msg = (await HttpUtil.post('/panel/api/setting/2fa/setup', undefined, {
        silent: true,
      })) as ApiMsg<TwoFactorSetup>;
      if (msg?.success && msg.obj) {
        setTfaSetup(msg.obj);
        setTfaPassword('');
        setTfaCode('');
      } else if (msg?.msg) {
        messageApi.error(msg.msg);
      }
    } finally {
      setTfaLoading(false);
    }
  }, [messageApi]);

  const confirmEnable2fa = useCallback(async () => {
    if (!tfaSetup) return;
    setTfaLoading(true);
    try {
      const msg = (await HttpUtil.post(
        '/panel/api/setting/2fa/enable',
        {
          currentPassword: tfaPassword,
          secret: tfaSetup.secret,
          code: tfaCode,
        },
        { silent: true },
      )) as ApiMsg;
      if (msg?.success) {
        messageApi.success(msg.msg || t('pages.settings.twoFactorEnabledMsg'));
        setTfaSetup(null);
        setTfaPassword('');
        setTfaCode('');
        await load2faStatus();
      } else if (msg?.msg) {
        messageApi.error(msg.msg);
      }
    } finally {
      setTfaLoading(false);
    }
  }, [tfaSetup, tfaPassword, tfaCode, messageApi, t, load2faStatus]);

  const confirmDisable2fa = useCallback(async () => {
    setTfaLoading(true);
    try {
      const msg = (await HttpUtil.post(
        '/panel/api/setting/2fa/disable',
        {
          currentPassword: tfaPassword,
          code: tfaCode,
        },
        { silent: true },
      )) as ApiMsg;
      if (msg?.success) {
        messageApi.success(msg.msg || t('pages.settings.twoFactorDisabledMsg'));
        setTfaPassword('');
        setTfaCode('');
        await load2faStatus();
      } else if (msg?.msg) {
        messageApi.error(msg.msg);
      }
    } finally {
      setTfaLoading(false);
    }
  }, [tfaPassword, tfaCode, messageApi, t, load2faStatus]);

  return (
    <>
      {messageContextHolder}
      <SettingListItem paddings="small" title={t('pages.settings.oldUsername')}>
        <Input
          value={user.oldUsername}
          autoComplete="username"
          onChange={(e) => updateUserField('oldUsername', e.target.value)}
        />
      </SettingListItem>
      <SettingListItem paddings="small" title={t('pages.settings.currentPassword')}>
        <Input.Password
          value={user.oldPassword}
          autoComplete="current-password"
          onChange={(e) => updateUserField('oldPassword', e.target.value)}
        />
      </SettingListItem>
      <SettingListItem paddings="small" title={t('pages.settings.newUsername')}>
        <Input
          value={user.newUsername}
          onChange={(e) => updateUserField('newUsername', e.target.value)}
        />
      </SettingListItem>
      <SettingListItem paddings="small" title={t('pages.settings.newPassword')}>
        <Input.Password
          value={user.newPassword}
          autoComplete="new-password"
          onChange={(e) => updateUserField('newPassword', e.target.value)}
        />
      </SettingListItem>
      <div className="security-actions">
        <Space style={{ padding: '0 20px' }}>
          <Button type="primary" loading={updating} onClick={sendUpdateUser}>
            {t('confirm')}
          </Button>
        </Space>
      </div>

      <Divider />

      <SettingListItem
        paddings="small"
        title={t('pages.settings.twoFactorTitle')}
        description={t('pages.settings.twoFactorDesc')}
      >
        <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
          <Space wrap>
            <Tag color={tfaStatus.enabled ? 'green' : 'default'}>
              {tfaStatus.enabled
                ? t('pages.settings.twoFactorStatusEnabled')
                : t('pages.settings.twoFactorStatusDisabled')}
            </Tag>
            {tfaStatus.disabledByEnv && (
              <Tag color="orange">{t('pages.settings.twoFactorBypassedByEnv')}</Tag>
            )}
            {!tfaStatus.enabled && !tfaSetup && (
              <Button type="primary" size="small" loading={tfaLoading} onClick={startSetup2fa}>
                {t('pages.settings.twoFactorEnableBtn')}
              </Button>
            )}
          </Space>

          {!tfaStatus.enabled && tfaSetup && (
            <Space orientation="vertical" size="small" style={{ width: '100%', maxWidth: 360 }}>
              <Typography.Text type="secondary">
                {t('pages.settings.twoFactorScanTip')}
              </Typography.Text>
              <QRCode value={tfaSetup.uri} size={180} bgColor="#ffffff" color="#000000" />
              <Typography.Text copyable code>
                {tfaSetup.secret}
              </Typography.Text>
              <Input.Password
                placeholder={t('pages.settings.currentPassword')}
                value={tfaPassword}
                onChange={(e) => setTfaPassword(e.target.value)}
              />
              <Input
                placeholder={t('pages.login.twoFactorCodePlaceholder')}
                inputMode="numeric"
                maxLength={6}
                value={tfaCode}
                onChange={(e) => setTfaCode(e.target.value)}
              />
              <Space>
                <Button type="primary" loading={tfaLoading} onClick={confirmEnable2fa}>
                  {t('confirm')}
                </Button>
                <Button onClick={() => setTfaSetup(null)}>{t('cancel')}</Button>
              </Space>
            </Space>
          )}

          {tfaStatus.enabled && (
            <Space orientation="vertical" size="small" style={{ width: '100%', maxWidth: 360 }}>
              <Input.Password
                placeholder={t('pages.settings.currentPassword')}
                value={tfaPassword}
                onChange={(e) => setTfaPassword(e.target.value)}
              />
              {!tfaStatus.disabledByEnv && (
                <Input
                  placeholder={t('pages.login.twoFactorCodePlaceholder')}
                  inputMode="numeric"
                  maxLength={6}
                  value={tfaCode}
                  onChange={(e) => setTfaCode(e.target.value)}
                />
              )}
              <Button danger loading={tfaLoading} onClick={confirmDisable2fa}>
                {t('pages.settings.twoFactorDisableBtn')}
              </Button>
            </Space>
          )}

          <Alert
            type="info"
            showIcon
            message={t('pages.settings.twoFactorRecoveryTitle')}
            description={
              <Typography.Text code style={{ fontSize: 12 }}>
                sudo /usr/local/bin/xray-panel-rs --disable-2fa
              </Typography.Text>
            }
          />
        </Space>
      </SettingListItem>
    </>
  );
}
