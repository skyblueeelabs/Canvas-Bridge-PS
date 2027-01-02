use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use reqwest::Client;
use serde_json::{json, Value};

use crate::models::{ProviderBalance, ProviderProfile, ProviderProtocol};

use super::runninghub::{normalize_runninghub_origin, runninghub_host_header};
use super::sd_webui::normalize_sd_webui_base;
use super::truncate;

pub(super) fn balance_origin(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            let mut origin = format!("{}://{}", parsed.scheme(), host);
            if let Some(port) = parsed.port() {
                origin.push_str(&format!(":{}", port));
            }
            return origin;
        }
    }
    trimmed.to_string()
}

pub(super) fn json_str_or_num(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    } else if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    } else if let Some(n) = v.as_u64() {
        return Some(n.to_string());
    } else if let Some(n) = v.as_f64() {
        if n.is_finite() {
            return Some(format!("{:.2}", n));
        }
    }
    None
}

pub(super) fn currency_symbol(code: &str) -> &'static str {
    match code.trim().to_ascii_uppercase().as_str() {
        "CNY" | "RMB" => "¥",
        "USD" => "$",
        "EUR" => "€",
        _ => "",
    }
}

pub(super) fn format_money_compact(val: &str, currency: &str) -> String {
    let sym = currency_symbol(currency);
    let trimmed = val.trim();
    if let Ok(num) = trimmed.parse::<f64>() {
        if num.is_finite() {
            let formatted = format!("{:.2}", num);
            return if sym.is_empty() && !currency.trim().is_empty() {
                format!("{} {}", formatted, currency.trim().to_ascii_uppercase())
            } else {
                format!("{}{}", sym, formatted)
            };
        }
    }
    if sym.is_empty() {
        trimmed.to_string()
    } else {
        format!("{}{}", sym, trimmed)
    }
}

pub(super) fn format_coins_compact(val: &str) -> String {
    let trimmed = val.trim();
    if let Ok(n) = trimmed.parse::<i64>() {
        // 千分位格式化，提升可读性
        let negative = n < 0;
        let digits = n.unsigned_abs().to_string();
        let mut out = String::new();
        for (i, ch) in digits.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        let formatted: String = out.chars().rev().collect();
        return if negative {
            format!("-{}", formatted)
        } else {
            formatted
        };
    }
    trimmed.to_string()
}

pub(super) fn format_rate_compact(rate: f64) -> String {
    if (rate - rate.round()).abs() < 1e-6 {
        format!("{:.0}", rate.round())
    } else {
        let s = format!("{:.2}", rate);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// 读取 NewAPI / OneAPI 中转站（如 Tokeness）的公开 `/api/status` 人民币汇率（usd_exchange_rate / price）
pub(super) async fn fetch_relay_cny_rate(client: &Client, origin: &str) -> Option<f64> {
    let url = format!("{}/api/status", origin);
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    let data = v.get("data").unwrap_or(&v);
    let rate = data
        .get("usd_exchange_rate")
        .or_else(|| data.get("price"))
        .and_then(|x| x.as_f64())?;
    if rate.is_finite() && rate > 1.0 && rate <= 100.0 {
        Some(rate)
    } else {
        None
    }
}

pub(super) fn format_relay_balance(
    remain_usd: f64,
    total_usd: Option<f64>,
    used_usd: Option<f64>,
    cny_rate: Option<f64>,
) -> (String, String) {
    if let Some(rate) = cny_rate {
        let remain_cny = remain_usd * rate;
        let mut detail = format!(
            "≈ ${:.2}（汇率 1:{}）",
            remain_usd,
            format_rate_compact(rate)
        );
        if let (Some(t), Some(u)) = (total_usd, used_usd) {
            detail.push_str(&format!(" · 总额 ¥{:.2} · 已用 ¥{:.2}", t * rate, u * rate));
        } else if let Some(t) = total_usd {
            detail.push_str(&format!(" · 总额 ¥{:.2}", t * rate));
        }
        (format!("¥{:.2}", remain_cny), detail)
    } else {
        let detail = match (total_usd, used_usd) {
            (Some(t), Some(u)) => format!("总额度 ${:.2} · 已用 ${:.2}", t, u),
            _ => String::new(),
        };
        (format!("${:.2}", remain_usd), detail)
    }
}

/// 统一查询各供应商余额 / 账户状态（RunningHub、DeepSeek、硅基流动、Kimi、小米 MiMo、NewAPI/OneAPI 中转、本地 SD 等）
pub async fn fetch_provider_balance(
    client: &Client,
    profile: &ProviderProfile,
) -> Result<ProviderBalance> {
    let checked_at = Utc::now().to_rfc3339();
    if profile.protocol == ProviderProtocol::SdWebUi {
        let base = normalize_sd_webui_base(&profile.base_url);
        return Ok(ProviderBalance {
            supported: true,
            summary: "本地免费".to_string(),
            detail: format!("本机部署 · {}", base),
            checked_at,
        });
    }
    if profile.protocol == ProviderProtocol::ComfyUi {
        return super::comfyui::fetch_comfyui_status(client, profile).await;
    }

    let tag = profile.preset_tag.trim().to_ascii_lowercase();
    let lower_url = profile.base_url.trim().to_ascii_lowercase();
    let is_runninghub = profile.protocol == ProviderProtocol::RunningHub
        || tag == "runninghub"
        || lower_url.contains("runninghub.cn")
        || lower_url.contains("runninghub.ai");
    let is_deepseek = tag == "deepseek" || lower_url.contains("deepseek.com");
    let is_siliconflow = tag == "siliconflow" || lower_url.contains("siliconflow.");
    let is_moonshot = tag == "moonshot" || lower_url.contains("moonshot.");
    let is_mimo = tag == "mimo" || lower_url.contains("xiaomimimo.com");

    // 已知官方暂不开放 API Key 余额接口的渠道直接返回不支持，避免无效网络请求
    let known_unsupported = profile.protocol == ProviderProtocol::Gemini
        || matches!(
            tag.as_str(),
            "openai"
                | "gemini"
                | "dashscope"
                | "ark"
                | "bigmodel"
                | "hunyuan"
                | "minimax"
                | "longcat"
        )
        || lower_url.contains("api.openai.com")
        || lower_url.contains("googleapis.com")
        || lower_url.contains("dashscope.aliyuncs.com")
        || lower_url.contains("volces.com")
        || lower_url.contains("bigmodel.cn")
        || lower_url.contains("hunyuan.cloud.tencent.com")
        || lower_url.contains("minimaxi.com")
        || lower_url.contains("minimax.chat")
        || lower_url.contains("longcat.chat");

    if known_unsupported
        && !is_runninghub
        && !is_deepseek
        && !is_siliconflow
        && !is_moonshot
        && !is_mimo
    {
        return Ok(ProviderBalance {
            supported: false,
            summary: "该平台暂不支持 API 查余额".to_string(),
            detail: "可点击「官网」在官方控制台查看余额与账单".to_string(),
            checked_at,
        });
    }

    let key = profile.api_key.trim();
    if key.is_empty() {
        return Err(anyhow!("请先填写 API Key 再查询余额"));
    }

    let timeout = Duration::from_secs(18);

    // 1. RunningHub: POST /uc/openapi/accountStatus
    if is_runninghub {
        let origin = normalize_runninghub_origin(&profile.base_url);
        let url = format!("{}/uc/openapi/accountStatus", origin);
        let mut req = client
            .post(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .json(&json!({ "apikey": key }));
        if let Some(host) = runninghub_host_header(&origin) {
            req = req.header("Host", host);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("请求 RunningHub 余额接口失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "RunningHub 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("RunningHub 余额返回非 JSON: {}", truncate(&text, 240)))?;
        if let Some(code) = v.get("code").and_then(|c| c.as_i64()) {
            if code != 0 {
                let msg = v
                    .get("msg")
                    .or_else(|| v.get("message"))
                    .and_then(|m| m.as_str())
                    .unwrap_or("未知错误");
                return Err(anyhow!("RunningHub 查询余额失败 (code={}): {}", code, msg));
            }
        }
        let data = v.get("data").unwrap_or(&v);
        let coins = data.get("remainCoins").and_then(json_str_or_num);
        let point = data.get("remainPoint").and_then(json_str_or_num);
        let money = data.get("remainMoney").and_then(json_str_or_num);
        let currency = data
            .get("currency")
            .and_then(|c| c.as_str())
            .unwrap_or("CNY");
        let tasks = data.get("currentTaskCounts").and_then(json_str_or_num);
        let api_type = data
            .get("apiType")
            .and_then(|s| s.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut parts = Vec::new();
        if let Some(c) = coins {
            parts.push(format!("{} RH币", format_coins_compact(&c)));
        } else if let Some(p) = point {
            parts.push(format!("{} 积分", p));
        }
        if let Some(m) = money {
            parts.push(format_money_compact(&m, currency));
        }
        let summary = if parts.is_empty() {
            "查询成功（无余额字段）".to_string()
        } else {
            parts.join(" · ")
        };

        let mut details = Vec::new();
        if let Some(t) = tasks {
            details.push(format!("运行中任务 {}", t));
        }
        if let Some(at) = api_type {
            details.push(format!("类型 {}", at));
        }
        return Ok(ProviderBalance {
            supported: true,
            summary,
            detail: details.join(" · "),
            checked_at,
        });
    }

    let origin = balance_origin(&profile.base_url);
    if origin.is_empty() {
        return Err(anyhow!("请先填写接口地址"));
    }

    // 2. DeepSeek: GET /user/balance
    if is_deepseek {
        let url = format!("{}/user/balance", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求 DeepSeek 余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "DeepSeek 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("DeepSeek 余额返回非 JSON: {}", truncate(&text, 240)))?;
        let mut summaries = Vec::new();
        let mut details = Vec::new();
        if let Some(infos) = v.get("balance_infos").and_then(|b| b.as_array()) {
            for info in infos {
                let cur = info
                    .get("currency")
                    .and_then(|c| c.as_str())
                    .unwrap_or("CNY");
                if let Some(total) = info.get("total_balance").and_then(json_str_or_num) {
                    summaries.push(format_money_compact(&total, cur));
                }
                let granted = info.get("granted_balance").and_then(json_str_or_num);
                let topped = info.get("topped_up_balance").and_then(json_str_or_num);
                if granted.is_some() || topped.is_some() {
                    details.push(format!(
                        "充值 {} / 赠金 {}",
                        format_money_compact(topped.as_deref().unwrap_or("0"), cur),
                        format_money_compact(granted.as_deref().unwrap_or("0"), cur)
                    ));
                }
            }
        }
        let summary = if summaries.is_empty() {
            if v.get("is_available").and_then(|b| b.as_bool()) == Some(false) {
                "余额不足".to_string()
            } else {
                "查询成功".to_string()
            }
        } else {
            summaries.join(" · ")
        };
        return Ok(ProviderBalance {
            supported: true,
            summary,
            detail: details.join("；"),
            checked_at,
        });
    }

    // 3. SiliconFlow / 硅基流动: GET /v1/user/info
    if is_siliconflow {
        let url = format!("{}/v1/user/info", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求硅基流动余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "硅基流动查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("硅基流动余额返回非 JSON: {}", truncate(&text, 240)))?;
        let data = v.get("data").unwrap_or(&v);
        let total = data
            .get("totalBalance")
            .or_else(|| data.get("balance"))
            .and_then(json_str_or_num)
            .unwrap_or_else(|| "0.00".to_string());
        let charge = data.get("chargeBalance").and_then(json_str_or_num);
        let gift = data.get("balance").and_then(json_str_or_num);
        let mut details = Vec::new();
        if let Some(c) = charge {
            details.push(format!("充值 {}", format_money_compact(&c, "CNY")));
        }
        if let Some(g) = gift {
            details.push(format!("赠金 {}", format_money_compact(&g, "CNY")));
        }
        return Ok(ProviderBalance {
            supported: true,
            summary: format_money_compact(&total, "CNY"),
            detail: details.join(" / "),
            checked_at,
        });
    }

    // 4. Moonshot / Kimi: GET /v1/users/me/balance
    if is_moonshot {
        let url = format!("{}/v1/users/me/balance", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求 Moonshot 余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "Moonshot 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("Moonshot 余额返回非 JSON: {}", truncate(&text, 240)))?;
        let data = v.get("data").unwrap_or(&v);
        let avail = data
            .get("available_balance")
            .and_then(json_str_or_num)
            .unwrap_or_else(|| "0.00".to_string());
        let cash = data.get("cash_balance").and_then(json_str_or_num);
        let voucher = data.get("voucher_balance").and_then(json_str_or_num);
        let mut details = Vec::new();
        if let Some(c) = cash {
            details.push(format!("现金 {}", format_money_compact(&c, "CNY")));
        }
        if let Some(vc) = voucher {
            details.push(format!("代金券 {}", format_money_compact(&vc, "CNY")));
        }
        return Ok(ProviderBalance {
            supported: true,
            summary: format_money_compact(&avail, "CNY"),
            detail: details.join(" / "),
            checked_at,
        });
    }

    // 4.5 小米 MiMo: 按量计费 GET /v1/platform/balance 或订阅套餐 GET /v1/platform/token_plan
    if is_mimo {
        let is_token_plan = key.starts_with("tp-") || lower_url.contains("token-plan");
        if is_token_plan {
            let url = format!("{}/v1/platform/token_plan", origin);
            let resp = client
                .get(&url)
                .timeout(timeout)
                .bearer_auth(key)
                .send()
                .await
                .with_context(|| format!("请求小米 MiMo Token Plan 余额失败: {}", url))?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(anyhow!(
                    "小米 MiMo 查询套餐余量失败 HTTP {}: {}",
                    status.as_u16(),
                    truncate(&text, 240)
                ));
            }
            let v: Value = serde_json::from_str(&text)
                .with_context(|| format!("小米 MiMo 返回非 JSON: {}", truncate(&text, 240)))?;
            let plan = v
                .get("plan_code")
                .and_then(|s| s.as_str())
                .unwrap_or("套餐")
                .to_ascii_uppercase();
            let quota = v.get("quota");
            let total = quota
                .and_then(|q| q.get("total_credits"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0);
            let remain = quota
                .and_then(|q| q.get("remaining_credits"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0);
            let pct = if total > 0.0 {
                (remain / total * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let end_at = v
                .get("period")
                .and_then(|p| p.get("end_at"))
                .and_then(|s| s.as_str())
                .map(|s| s.chars().take(10).collect::<String>());
            let mut detail = format!("剩余 {:.0} / {:.0} credits", remain, total);
            if let Some(end) = end_at.filter(|s| !s.is_empty()) {
                detail.push_str(&format!(" · 周期至 {}", end));
            }
            return Ok(ProviderBalance {
                supported: true,
                summary: format!("{} 剩 {:.1}%", plan, pct),
                detail,
                checked_at,
            });
        }

        let url = format!("{}/v1/platform/balance", origin);
        let resp = client
            .get(&url)
            .timeout(timeout)
            .bearer_auth(key)
            .send()
            .await
            .with_context(|| format!("请求小米 MiMo 余额失败: {}", url))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "小米 MiMo 查询余额失败 HTTP {}: {}",
                status.as_u16(),
                truncate(&text, 240)
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .with_context(|| format!("小米 MiMo 余额返回非 JSON: {}", truncate(&text, 240)))?;
        let mut summaries = Vec::new();
        let mut details = Vec::new();
        if let Some(infos) = v.get("balance_infos").and_then(|b| b.as_array()) {
            for info in infos {
                let cur = info
                    .get("currency")
                    .and_then(|c| c.as_str())
                    .unwrap_or("CNY");
                let total = info
                    .get("total_available")
                    .or_else(|| info.get("total_balance"))
                    .and_then(json_str_or_num);
                if let Some(t) = total {
                    summaries.push(format_money_compact(&t, cur));
                }
                let mut sub = Vec::new();
                if let Some(cash) = info.get("cash_balance").and_then(json_str_or_num) {
                    sub.push(format!("现金 {}", format_money_compact(&cash, cur)));
                }
                if let Some(gift) = info.get("gift_balance").and_then(json_str_or_num) {
                    sub.push(format!("赠金 {}", format_money_compact(&gift, cur)));
                }
                if let Some(credit) = info.get("credit_available").and_then(json_str_or_num) {
                    if credit.parse::<f64>().unwrap_or(0.0) > 0.0 {
                        sub.push(format!("授信 {}", format_money_compact(&credit, cur)));
                    }
                }
                if !sub.is_empty() {
                    details.push(sub.join(" / "));
                }
            }
        }
        let summary = if summaries.is_empty() {
            if v.get("is_available").and_then(|b| b.as_bool()) == Some(false) {
                "余额不足".to_string()
            } else {
                "查询成功".to_string()
            }
        } else {
            summaries.join(" · ")
        };
        return Ok(ProviderBalance {
            supported: true,
            summary,
            detail: details.join("；"),
            checked_at,
        });
    }

    // 5. OpenAI 兼容中转（NewAPI / OneAPI / Tokeness 等）通用尝试
    // 仅当接口明确返回 404/405/501 或 200 无余额字段时才判定 supported=false；
    // 网络超时、代理抖动、401/403 鉴权、429 限流或 5xx 异常一律返回 Err（可重试），绝不误报“不支持查余额”
    let is_tokeness = tag == "tokeness" || lower_url.contains("tokeness.");
    let mut transient_err: Option<String> = None;

    // 5a: /v1/dashboard/billing/subscription + /v1/dashboard/billing/usage
    let sub_url = format!("{}/v1/dashboard/billing/subscription", origin);
    match client
        .get(&sub_url)
        .timeout(timeout)
        .bearer_auth(key)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                if let Ok(sub_val) = resp.json::<Value>().await {
                    let hard_limit = sub_val
                        .get("hard_limit_usd")
                        .or_else(|| sub_val.get("system_hard_limit_usd"))
                        .and_then(|x| x.as_f64());
                    if let Some(limit) = hard_limit {
                        if limit >= 100_000_000.0 {
                            return Ok(ProviderBalance {
                                supported: true,
                                summary: "无限额度".to_string(),
                                detail: "中转令牌未设上限".to_string(),
                                checked_at,
                            });
                        }
                        let end_date = (Utc::now() + chrono::Duration::days(1))
                            .format("%Y-%m-%d")
                            .to_string();
                        let usage_url = format!(
                            "{}/v1/dashboard/billing/usage?start_date=2000-01-01&end_date={}",
                            origin, end_date
                        );
                        let used_usd = match client
                            .get(&usage_url)
                            .timeout(timeout)
                            .bearer_auth(key)
                            .send()
                            .await
                        {
                            Ok(u_resp) if u_resp.status().is_success() => u_resp
                                .json::<Value>()
                                .await
                                .ok()
                                .and_then(|u| u.get("total_usage").and_then(|x| x.as_f64()))
                                .map(|cents| cents / 100.0),
                            _ => None,
                        };
                        if let Some(used) = used_usd {
                            let remain = (limit - used).max(0.0);
                            let cny_rate = fetch_relay_cny_rate(client, &origin).await;
                            let (summary, detail) =
                                format_relay_balance(remain, Some(limit), Some(used), cny_rate);
                            return Ok(ProviderBalance {
                                supported: true,
                                summary,
                                detail,
                                checked_at,
                            });
                        }
                        let cny_rate = fetch_relay_cny_rate(client, &origin).await;
                        let (summary, detail) = if let Some(rate) = cny_rate {
                            (
                                format!("总额 ¥{:.2}", limit * rate),
                                format!(
                                    "≈ ${:.2}（汇率 1:{}）· 未返回已用明细",
                                    limit,
                                    format_rate_compact(rate)
                                ),
                            )
                        } else {
                            (
                                format!("总额度 ${:.2}", limit),
                                "未返回已用明细".to_string(),
                            )
                        };
                        return Ok(ProviderBalance {
                            supported: true,
                            summary,
                            detail,
                            checked_at,
                        });
                    }
                }
            } else {
                let code = status.as_u16();
                if matches!(code, 401 | 403) {
                    transient_err =
                        Some(format!("余额接口鉴权失败 (HTTP {})，请检查 API Key", code));
                } else if code == 429 || (status.is_server_error() && code != 501) {
                    transient_err =
                        Some(format!("余额接口暂时繁忙或不可用 (HTTP {})，请重试", code));
                } else if is_tokeness && !matches!(code, 404 | 405 | 501) {
                    transient_err = Some(format!("Tokeness 余额查询失败 (HTTP {})", code));
                }
            }
        }
        Err(e) => {
            transient_err = Some(format!("请求余额接口超时或网络异常: {}", e));
        }
    }

    // 5b: /dashboard/billing/credit_grants
    let grants_url = format!("{}/dashboard/billing/credit_grants", origin);
    match client
        .get(&grants_url)
        .timeout(timeout)
        .bearer_auth(key)
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status();
            if status.is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(avail) = v.get("total_available").and_then(|x| x.as_f64()) {
                        let granted = v.get("total_granted").and_then(|x| x.as_f64());
                        let used = v.get("total_used").and_then(|x| x.as_f64());
                        let cny_rate = fetch_relay_cny_rate(client, &origin).await;
                        let (summary, detail) =
                            format_relay_balance(avail, granted, used, cny_rate);
                        return Ok(ProviderBalance {
                            supported: true,
                            summary,
                            detail,
                            checked_at,
                        });
                    }
                }
            } else if transient_err.is_none() {
                let code = status.as_u16();
                if matches!(code, 401 | 403) {
                    transient_err =
                        Some(format!("余额接口鉴权失败 (HTTP {})，请检查 API Key", code));
                } else if code == 429 || (status.is_server_error() && code != 501) {
                    transient_err =
                        Some(format!("余额接口暂时繁忙或不可用 (HTTP {})，请重试", code));
                }
            }
        }
        Err(e) => {
            if transient_err.is_none() {
                transient_err = Some(format!("请求余额接口超时或网络异常: {}", e));
            }
        }
    }

    if let Some(err_msg) = transient_err {
        return Err(anyhow!(err_msg));
    }
    if is_tokeness {
        return Err(anyhow!("Tokeness 余额接口未返回有效额度，请点击刷新重试"));
    }

    Ok(ProviderBalance {
        supported: false,
        summary: "该渠道暂不支持 API 查余额".to_string(),
        detail: "该接口未提供标准余额查询端点，可在官网查看".to_string(),
        checked_at,
    })
}
