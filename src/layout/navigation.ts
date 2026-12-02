import { Activity, Cable, Globe2, Layers, LayoutDashboard, ListFilter, Settings2, ShieldCheck, Wrench } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import type { NavTab } from "../types";

type PageInfo = { title: string; group: string; icon: LucideIcon; description: string; help: string };

export const pages: Record<NavTab, PageInfo> = {
  home: { title: "网络总览", group: "我的电脑", icon: LayoutDashboard, description: "切换代理、指定软件走本地宽带，并检查当前网络出口。", help: "下载是电脑接收的数据，上传是电脑发出的数据。想知道哪个软件正在用网，打开「流量明细」。" },
  processes: { title: "后台管理", group: "我的电脑", icon: Layers, description: "实时扫描后台软件与延伸服务（如 WPS 组件），一键批量退出或全部走本地网络。", help: "同类软件衍生出的多个后台进程会自动合并成一组。「一键退出」会自动二次复检是否还有残留；「走本地网络」会同步放行该软件及其衍生目录子进程。" },
  devices: { title: "流量明细", group: "我的电脑", icon: Activity, description: "查看软件流向与网卡、一键切换「强制本地 / 强制代理 / 不管」、汇总近 30 天用量并导出报错日志。", help: "点软件名可直接管理它是强制走本地、强制走代理还是恢复默认（不管）；「月度统计与网卡」汇总最近 30 天（一个月）的下载与上传总量；「日志与报错」可查看并导出运行与崩溃日志。" },
  proxy: { title: "电脑代理", group: "上网方式", icon: Cable, description: "选择一条代理线路，让这台电脑的软件通过它上网。", help: "电脑上已有代理软件时，先打开它，再选择它显示的端口号。手里有服务商发来的链接或二维码时，可以先到「我的线路」添加，再回来选择它。" },
  subscriptions: { title: "我的线路", group: "上网方式", icon: Globe2, description: "添加服务商提供的链接或二维码，选择要用的上网线路。", help: "一个订阅可以包含多条线路。「更新」向服务商获取最新列表，勾选需要的地区节点即可使用。" },
  bypass: { title: "直连软件", group: "上网方式", icon: ListFilter, description: "选择哪些软件继续使用原来的宽带或 Wi-Fi。", help: "例如浏览器需要代理，微信仍想使用本地网络，就在这里勾选微信。规则在 WinGate 管理连接时生效，也可以按程序文件名添加其他软件。" },
  audit: { title: "检查网络", group: "排查问题", icon: ShieldCheck, description: "检查网站看到的公网地址，以及浏览器是否会透露其他地址。", help: "公网 IP 是网站看到的网络地址。WebRTC 是网页语音和视频常用的连接方式，检测会检查它是否显示了额外的公网地址。检测会访问外部服务。" },
  recovery: { title: "恢复网络", group: "排查问题", icon: Wrench, description: "关闭代理后仍打不开网页时，可以在这里恢复上网设置。", help: "恢复操作会停止 WinGate 的代理，关闭 Windows 系统代理并刷新域名缓存。如果你平时靠公司或其他软件的代理上网，之后可能需要重新开启它。" },
  settings: { title: "软件设置", group: "偏好设置", icon: Settings2, description: "调整开机启动、窗口关闭方式、流量记录和界面外观。", help: "托盘在任务栏时钟旁边。开启后台运行后，关闭窗口仍会留下 WinGate 图标；点击图标能重新打开窗口。" },
};
