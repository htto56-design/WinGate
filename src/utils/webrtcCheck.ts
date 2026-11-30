import type { WebRtcLeakResult } from "../types";

const IPV4_REGEX = /\b(?:\d{1,3}\.){3}\d{1,3}\b/g;

function isPrivateIpv4(ip: string): boolean {
  const parts = ip.split(".").map(Number);
  if (parts.length !== 4 || parts.some((n) => Number.isNaN(n) || n > 255)) {
    return false;
  }
  const [a, b] = parts;
  return (
    a === 10 ||
    a === 127 ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 169 && b === 254) ||
    a === 0
  );
}

/**
 * 通过真实 RTCPeerConnection + 公共 STUN 收集 ICE 候选，检测 WebRTC 暴露的局域网 IP 与公网 IP。
 * 公网 IP 归属地详情随后由 Rust 后端 `ip_geo_lookup` 并发精准反查。
 */
export async function runWebRtcLeakTest(opts?: {
  domesticIp?: string;
  effectiveIp?: string;
  proxyActive?: boolean;
}): Promise<WebRtcLeakResult> {
  if (typeof window === "undefined" || typeof RTCPeerConnection === "undefined") {
    return {
      checked: false,
      status: "unsupported",
      title: "当前环境不支持 WebRTC 探测",
      detail: "未能调用内置浏览器的实时通信接口。",
      publicIps: [],
      publicIpDetails: [],
      localIps: [],
      mdnsProtected: false,
    };
  }

  const publicSet = new Set<string>();
  const localSet = new Set<string>();
  let mdnsProtected = false;

  const pc = new RTCPeerConnection({
    iceServers: [
      { urls: "stun:stun.cloudflare.com:3478" },
      { urls: "stun:stun.l.google.com:19302" },
      { urls: "stun:stun.miwifi.com:3478" },
    ],
  });

  try {
    pc.createDataChannel("wingate-leak-probe");

    await new Promise<void>((resolve) => {
      const timer = window.setTimeout(() => resolve(), 2000);

      pc.onicecandidate = (evt) => {
        if (!evt.candidate) {
          window.clearTimeout(timer);
          resolve();
          return;
        }
        const cand = evt.candidate.candidate || "";
        if (cand.includes(".local")) {
          mdnsProtected = true;
        }
        const matches = cand.match(IPV4_REGEX) ?? [];
        for (const ip of matches) {
          if (ip === "0.0.0.0" || ip.startsWith("127.")) continue;
          if (isPrivateIpv4(ip)) {
            localSet.add(ip);
          } else {
            publicSet.add(ip);
          }
        }
      };

      pc.onicegatheringstatechange = () => {
        if (pc.iceGatheringState === "complete") {
          window.clearTimeout(timer);
          resolve();
        }
      };

      void pc
        .createOffer()
        .then((offer) => pc.setLocalDescription(offer))
        .catch(() => {
          window.clearTimeout(timer);
          resolve();
        });
    });
  } finally {
    pc.onicecandidate = null;
    pc.close();
  }

  const publicIps = Array.from(publicSet);
  const localIps = Array.from(localSet);
  const domestic = opts?.domesticIp?.trim() || "";
  const effective = opts?.effectiveIp?.trim() || "";
  const proxyActive = Boolean(opts?.proxyActive);

  const leakedDomesticPublic =
    proxyActive &&
    domestic.length > 0 &&
    effective.length > 0 &&
    domestic !== effective &&
    publicIps.includes(domestic);

  const publicDiffersFromProxy =
    proxyActive &&
    effective.length > 0 &&
    publicIps.some((ip) => ip !== effective);

  if (leakedDomesticPublic || publicDiffersFromProxy) {
    return {
      checked: true,
      status: "leak",
      title: "检测到 WebRTC 公网 IP 泄露",
      detail: `当前网页代理出口为 ${effective}，但 WebRTC 直连通道暴露了不同的真实公网 IP（下方已标出每个泄露 IP 的具体归属地与运营商）。`,
      publicIps,
      publicIpDetails: [],
      localIps,
      mdnsProtected,
    };
  }

  if (publicIps.length > 0 && !proxyActive) {
    return {
      checked: true,
      status: "notice",
      title: "当前直连状态，WebRTC 返回了本机宽带公网 IP",
      detail: "下方展示了 WebRTC 探测到的公网 IP 及其具体归属地；未开代理时返回宽带公网 IP 属于正常现象。",
      publicIps,
      publicIpDetails: [],
      localIps,
      mdnsProtected,
    };
  }

  if (localIps.length > 0) {
    return {
      checked: true,
      status: "notice",
      title: "未发现公网 IP 泄露（仅检测到局域网内网地址）",
      detail: `未暴露公网地址，仅检测到本机局域网 IP：${localIps.join("、")}。`,
      publicIps,
      publicIpDetails: [],
      localIps,
      mdnsProtected,
    };
  }

  return {
    checked: true,
    status: "safe",
    title: "未检测到 WebRTC 公网 IP 泄露",
    detail: mdnsProtected
      ? "内网地址已启用本地匿名化隐藏，且 STUN 探测未暴露异常公网 IP。"
      : "本次多节点 STUN 实时探测未发现公网或内网 IP 暴露。",
    publicIps,
    publicIpDetails: [],
    localIps,
    mdnsProtected,
  };
}
