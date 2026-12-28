import { useEffect, useRef, useState } from 'react';
import { tauriApi } from '../../services/api';
import { resolveViewTarget, type CollectionModalData, type Navigate, type ViewFocus } from '../../types';

interface DeepLinkRoutes {
  /** 集中导航入口（App.createNavigate 产物；合法 ViewType 校验收口于 types）。 */
  navigate: Navigate;
  openDetail: (id: string) => void;
  search: (q: string) => Promise<void> | void;
  selectDeveloper: (dev: string | null) => void;
  navigationVersion?: () => number;
  cancelLaunchpadFocus?: () => void;
  /** 广场深链定位：切至 `launchpad` 后高亮对应新品卡片。 */
  focusLaunchpadApp?: (appId: string) => void;
  /** 视图内落点（如「我的应用」的「有更新」签）；导航之后调用。 */
  focusView?: (focus: ViewFocus) => void;
  /** 应用合集深链：弹出合集预览弹窗（绝不自动安装）。 */
  openCollection?: (collection: CollectionModalData) => void;
}

interface UseDeepLinkParams {
  routes: DeepLinkRoutes;
  showToast: (msg: string, type?: 'info' | 'success' | 'warning' | 'error') => void;
}

/** 全局深链分发器类型（window 挂载点唯一声明处，挂载/卸载见 useDeepLink effect）。 */
declare global {
  interface Window {
    dispatchYeZiDeepLink?: (rawUrl: string) => void;
  }
}

export function useDeepLink({
  routes,
  showToast,
}: UseDeepLinkParams) {
  const {
    openDetail: handleOpenDetail,
    search: handleSearchChange,
    selectDeveloper: setSelectedDeveloper,
    navigate,
    focusView,
    focusLaunchpadApp: onFocusLaunchpadApp,
    openCollection,
  } = routes;
  // 深链安装守卫：`install_app` 深链仅暂存待确认状态——安装必须经由用户显式点击确认方可启动。
  const [stagedDeepLinkInstall, setStagedDeepLinkInstall] = useState<string | null>(null);

  const live = useRef(true);
  const lastDispatch = useRef(0);
  const handleDispatchDeepLink = async (rawUrl: string, request = ++lastDispatch.current, navigation = routes.navigationVersion?.()) => {
    const isCurrent = () => live.current && request === lastDispatch.current && navigation === routes.navigationVersion?.();
    if (isCurrent()) routes.cancelLaunchpadFocus?.();
    try {
      const action = await tauriApi.handleDeepLink(rawUrl);
      if (!isCurrent()) return;
      if (action.action === 'app_detail') {
        handleOpenDetail(action.payload.app_id);
      } else if (action.action === 'install_app') {
        // 绝不直接自深链自动安装——打开详情视图并弹出显式确认弹窗；安装仅在用户点击确认后启动。
        handleOpenDetail(action.payload.app_id);
        setStagedDeepLinkInstall(action.payload.app_id);
      } else if (action.action === 'search') {
        handleSearchChange(action.payload.query);
      } else if (action.action === 'developer_profile') {
        setSelectedDeveloper(action.payload.owner);
      } else if (action.action === 'open_view') {
        // 深链载荷是外部字符串：经 resolveViewTarget 收窄（含别名），未知视图静默忽略。
        const target = resolveViewTarget(action.payload.view);
        if (target) {
          navigate(target.view);
          if (target.focus) focusView?.(target.focus);
        }
      } else if (action.action === 'launchpad_app') {
        if (!isCurrent()) return;
        // 广场定位：切视图后由广场高亮卡片并打开项目，与点击卡片同一结果；绝不进入安装确认态。
        navigate('launchpad');
        onFocusLaunchpadApp?.(action.payload.app_id);
      } else if (action.action === 'collection') {
        // 合集深链：仅弹出合集预览弹窗，绝不触碰 stagedDeepLinkInstall 或自动安装。
        openCollection?.(action.payload);
      }
    } catch (e) {
      if (isCurrent()) showToast(String(e), 'error');
    }
  };

  const handleDispatchDeepLinkRef = useRef(handleDispatchDeepLink);
  handleDispatchDeepLinkRef.current = handleDispatchDeepLink;
  // 同一组件实例只查一次 CLI 深链参数：防 StrictMode 双挂载重复派发（后端亦为一次性 take()）。
  const cliCheckedRef = useRef(false);

  useEffect(() => {
    live.current = true;
    window.dispatchYeZiDeepLink = (rawUrl: string) =>
      void handleDispatchDeepLinkRef.current(rawUrl);

    if (!cliCheckedRef.current) {
      cliCheckedRef.current = true;
      // 检查 CLI 参数是否带有唤起协议 (如外部双击链接拉起新进程)
      const request = lastDispatch.current;
      const navigation = routes.navigationVersion?.();
      tauriApi.getCliDeepLink().then((cliLink) => {
        if (cliLink) {
          void handleDispatchDeepLinkRef.current(cliLink, request, navigation);
        }
      }).catch(() => {});
    }

    return () => {
      live.current = false;
      delete window.dispatchYeZiDeepLink;
    };
  }, []);

  return {
    stagedDeepLinkInstall,
    setStagedDeepLinkInstall,
    handleDispatchDeepLink,
  };
}
