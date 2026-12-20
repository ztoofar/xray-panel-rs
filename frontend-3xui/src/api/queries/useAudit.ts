import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';

import { httpRequest } from '@/api/http-init';
import { keys } from '@/api/queryKeys';

export interface SniffingDisabledInbound {
  id: number;
  remark: string;
  tag: string;
  protocol: string;
}

export interface AuditSettingsResponse {
  enabled: boolean;
  retentionDays: number;
  ignoreIps: boolean;
  maxLogSizeMb: number;
  logPath: string;
  logManaged: boolean;
  logSizeBytes: number;
  sniffingDisabledInbounds: SniffingDisabledInbound[];
}

export interface UpdateAuditSettingsInput {
  enabled?: boolean;
  retentionDays?: number;
  ignoreIps?: boolean;
  maxLogSizeMb?: number;
}

export interface AuditTotals {
  totalHits: number;
  uniqueDomains: number;
  activeClients: number;
}

export interface AuditDomainStat {
  domain: string;
  isIp: boolean;
  hits: number;
  clientCount: number;
  lastSeen: number;
  lastClientIp: string;
  lastClientEmail: string;
}

export interface AuditClientStat {
  email: string;
  hits: number;
  uniqueDomains: number;
  lastSeen: number;
  lastClientIp: string;
  clientIps: string[];
}

export interface AuditSummaryResponse {
  totals: AuditTotals;
  domains: {
    total: number;
    page: number;
    pageSize: number;
    items: AuditDomainStat[];
  };
  clients: AuditClientStat[];
}

export interface AuditSummaryParams {
  days: string;
  groupBy: 'root' | 'host';
  includeIp: boolean;
  email?: string;
  clientIp?: string;
  q?: string;
  page: number;
  pageSize: number;
}

export interface AuditDomainClientStat {
  email: string;
  hits: number;
  lastSeen: number;
  lastClientIp: string;
}

export interface AuditDomainClientsResponse {
  domain: string;
  total: number;
  page: number;
  pageSize: number;
  items: AuditDomainClientStat[];
}

export interface AuditDomainClientsParams {
  domain: string;
  days: string;
  groupBy: 'root' | 'host';
  includeIp: boolean;
  page: number;
  pageSize: number;
}

function extractErrorMessage(err: unknown): string {
  const e = err as {
    response?: { data?: { error?: string; msg?: string; message?: string } };
    message?: string;
  };
  return (
    e?.response?.data?.error ||
    e?.response?.data?.msg ||
    e?.response?.data?.message ||
    e?.message ||
    'Request failed'
  );
}

export function useAuditSettings() {
  return useQuery<AuditSettingsResponse>({
    queryKey: keys.audit.settings(),
    queryFn: async () => {
      const resp = await httpRequest('GET', '/api/audit/settings');
      return resp.data as AuditSettingsResponse;
    },
    staleTime: 15_000,
  });
}

export function useUpdateAuditSettings() {
  const queryClient = useQueryClient();
  return useMutation<AuditSettingsResponse, Error, UpdateAuditSettingsInput>({
    mutationFn: async (input) => {
      try {
        const resp = await httpRequest('PUT', '/api/audit/settings', input, {
          headers: { 'Content-Type': 'application/json' },
        });
        return resp.data as AuditSettingsResponse;
      } catch (err) {
        throw new Error(extractErrorMessage(err));
      }
    },
    onSuccess: (data) => {
      queryClient.setQueryData(keys.audit.settings(), data);
      void queryClient.invalidateQueries({ queryKey: keys.audit.root() });
    },
  });
}

export function useAuditSummary(params: AuditSummaryParams) {
  return useQuery<AuditSummaryResponse>({
    queryKey: keys.audit.summary(params),
    queryFn: async () => {
      const query: Record<string, string | number | boolean> = {
        days: params.days,
        groupBy: params.groupBy,
        includeIp: params.includeIp,
        page: params.page,
        pageSize: params.pageSize,
      };
      if (params.email) query.email = params.email;
      if (params.clientIp) query.clientIp = params.clientIp;
      if (params.q) query.q = params.q;
      const resp = await httpRequest('GET', '/api/audit/summary', undefined, { params: query });
      return resp.data as AuditSummaryResponse;
    },
    placeholderData: keepPreviousData,
    staleTime: 10_000,
  });
}

export function useAuditDomainClients(params: AuditDomainClientsParams, enabled: boolean) {
  return useQuery<AuditDomainClientsResponse>({
    queryKey: keys.audit.domainClients(params),
    queryFn: async () => {
      const resp = await httpRequest('GET', '/api/audit/domain-clients', undefined, {
        params: {
          domain: params.domain,
          days: params.days,
          groupBy: params.groupBy,
          includeIp: params.includeIp,
          page: params.page,
          pageSize: params.pageSize,
        },
      });
      return resp.data as AuditDomainClientsResponse;
    },
    enabled: enabled && !!params.domain,
    placeholderData: keepPreviousData,
  });
}

export function useClearAudit() {
  const queryClient = useQueryClient();
  return useMutation<{ deleted: number }, Error, { email?: string }>({
    mutationFn: async (input) => {
      try {
        const resp = await httpRequest('POST', '/api/audit/clear', input, {
          headers: { 'Content-Type': 'application/json' },
        });
        return resp.data as { deleted: number };
      } catch (err) {
        throw new Error(extractErrorMessage(err));
      }
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: keys.audit.root() });
    },
  });
}
