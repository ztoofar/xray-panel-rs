import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button, Modal, Space, Tag, Typography, message } from 'antd';
import { CloudDownloadOutlined, PoweroffOutlined, ReloadOutlined } from '@ant-design/icons';

import { HttpUtil } from '@/utils';
import { SettingListItem } from '@/components/ui';

interface ApiMsg<T> {
  success?: boolean;
  msg?: string;
  obj?: T;
}

interface PanelUpdateInfo {
  current?: string;
  latest?: string;
  tag?: string;
  updateAvailable?: boolean;
  releaseUrl?: string;
  publishedAt?: string;
  restarting?: boolean;
  restartRequired?: boolean;
  serviceUpdateRequired?: boolean;
}

async function waitForPanelRestart(expectedVersion?: string): Promise<boolean> {
  const basePath = (window.X_UI_BASE_PATH || '/').replace(/\/+$/, '');
  const healthUrl = `${basePath}/api/health`;
  const deadline = Date.now() + 45_000;
  let sawDown = false;

  // Give the old process a moment to exit before polling.
  await new Promise((r) => window.setTimeout(r, 1500));

  while (Date.now() < deadline) {
    try {
      const resp = await fetch(healthUrl, { cache: 'no-store' });
      if (resp.ok) {
        const data = (await resp.json().catch(() => null)) as { version?: string } | null;
        if (expectedVersion && data?.version === expectedVersion) {
          return true;
        }
        if (sawDown) {
          return true;
        }
      } else {
        sawDown = true;
      }
    } catch {
      sawDown = true;
    }
    await new Promise((r) => window.setTimeout(r, 1000));
  }
  return false;
}

export default function PanelUpdateSection() {
  const { t } = useTranslation();
  const [messageApi, messageContextHolder] = message.useMessage();
  const [modal, modalContextHolder] = Modal.useModal();
  const [info, setInfo] = useState<PanelUpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [updating, setUpdating] = useState(false);
  const [restartNeeded, setRestartNeeded] = useState(false);

  const check = useCallback(async () => {
    setChecking(true);
    try {
      const msg = (await HttpUtil.get('/panel/api/server/panelUpdateCheck', undefined, {
        silent: true,
      })) as ApiMsg<PanelUpdateInfo>;
      if (msg?.success && msg.obj) setInfo(msg.obj);
      else messageApi.error(msg?.msg || t('somethingWentWrong'));
    } catch {
      messageApi.error(t('pages.settings.panelUpdateCheckFailed'));
    } finally {
      setChecking(false);
    }
  }, [messageApi, t]);

  useEffect(() => {
    // oxlint-disable-next-line react/set-state-in-effect
    void check();
  }, [check]);

  const triggerRestartAndReload = useCallback(
    async (expectedVersion?: string) => {
      const hide = messageApi.loading(t('pages.settings.panelUpdateRestarting'), 0);
      try {
        const ready = await waitForPanelRestart(expectedVersion);
        hide();
        if (ready) {
          window.location.reload();
        } else {
          messageApi.warning(t('pages.settings.panelUpdateRestartRequired'));
        }
      } catch {
        hide();
      }
    },
    [messageApi, t],
  );

  const manualRestart = useCallback(async () => {
    setUpdating(true);
    try {
      const msg = (await HttpUtil.post('/panel/api/setting/restartPanel', undefined, {
        silent: true,
      })) as ApiMsg<unknown>;
      if (!msg?.success) {
        messageApi.error(msg?.msg || t('somethingWentWrong'));
        return;
      }
      await triggerRestartAndReload(info?.latest);
    } finally {
      setUpdating(false);
    }
  }, [info?.latest, messageApi, t, triggerRestartAndReload]);

  const runUpdate = () => {
    modal.confirm({
      title: t('pages.settings.panelUpdateConfirmTitle'),
      content: t('pages.settings.panelUpdateConfirmDesc'),
      okText: t('pages.settings.panelUpdateNow'),
      cancelText: t('cancel'),
      onOk: async () => {
        setUpdating(true);
        try {
          const msg = (await HttpUtil.post('/panel/api/server/panelUpdate', undefined, {
            silent: true,
          })) as ApiMsg<PanelUpdateInfo>;
          if (!msg?.success) {
            messageApi.error(msg?.msg || t('somethingWentWrong'));
            return;
          }
          if (msg.obj?.serviceUpdateRequired) {
            messageApi.warning(t('pages.settings.panelUpdateServiceOutdated'), 8);
          }
          if (msg.obj?.restarting) {
            await triggerRestartAndReload(msg.obj.latest);
          } else {
            setRestartNeeded(true);
            messageApi.warning(t('pages.settings.panelUpdateRestartRequired'));
          }
        } catch {
          messageApi.error(t('pages.settings.panelUpdateFailed'));
        } finally {
          setUpdating(false);
        }
      },
    });
  };

  return (
    <>
      {messageContextHolder}
      {modalContextHolder}
      <SettingListItem
        paddings="small"
        title={t('pages.settings.panelUpdate')}
        description={t('pages.settings.panelUpdateDesc')}
      >
        <Space orientation="vertical" size="small" style={{ width: '100%' }}>
          <Space wrap>
            <Tag>
              {t('pages.settings.panelUpdateCurrent')}: {info?.current || '—'}
            </Tag>
            {info &&
              (info.updateAvailable ? (
                <Tag color="orange">
                  {t('pages.settings.panelUpdateLatest')}: {info.latest}
                </Tag>
              ) : (
                <Tag color="green">{t('pages.settings.panelUpToDate')}</Tag>
              ))}
            <Button
              size="small"
              icon={<ReloadOutlined aria-hidden />}
              loading={checking}
              onClick={() => void check()}
            >
              {t('pages.settings.checkUpdate')}
            </Button>
            {info?.updateAvailable && !restartNeeded && (
              <Button
                size="small"
                type="primary"
                icon={<CloudDownloadOutlined aria-hidden />}
                loading={updating}
                onClick={runUpdate}
              >
                {t('pages.settings.panelUpdateNow')}
              </Button>
            )}
            {restartNeeded && (
              <Button
                size="small"
                type="primary"
                danger
                icon={<PoweroffOutlined aria-hidden />}
                loading={updating}
                onClick={() => void manualRestart()}
              >
                {t('pages.settings.restartPanel')}
              </Button>
            )}
          </Space>
          {info?.serviceUpdateRequired && (
            <Typography.Text type="warning" style={{ fontSize: 12 }}>
              {t('pages.settings.panelUpdateServiceOutdated')}
            </Typography.Text>
          )}
          {info?.releaseUrl && (
            <Typography.Link href={info.releaseUrl} target="_blank" rel="noreferrer">
              {t('pages.settings.panelReleaseNotes')}
            </Typography.Link>
          )}
        </Space>
      </SettingListItem>
    </>
  );
}
