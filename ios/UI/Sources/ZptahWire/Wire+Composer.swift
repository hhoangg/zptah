import Foundation
import ZptahUI

/// Models, commands, accounts and limits (web/protocol/src/wire.ts and methods.ts).
public extension Wire {
    /// The reply of `models.list`.
    static func catalog(_ json: Object) -> ModelCatalog? {
        guard let current = json["current"] as? Object, let model = string(current["model"]) else { return nil }
        let harness = string(current["harness"]) ?? ""
        let models = objects(json["models"]).compactMap { item -> ModelCatalog.Model? in
            guard let id = string(item["id"]) else { return nil }
            var result = ModelCatalog.Model(id: id, harness: string(item["harness"]) ?? "", name: string(item["name"]) ?? id, provider: string(item["provider"]))
            for setting in objects(item["settings"]) {
                guard let key = string(setting["id"]) else { continue }
                let kind = string(setting["kind"])
                if kind == "select", ["effort", "reasoning", "reasoningEffort", "thinking", "variant"].contains(key), result.effortKey == nil {
                    result.effortKey = key
                    result.defaultEffort = string(setting["value"])
                    result.efforts = objects(setting["options"]).compactMap { option in
                        string(option["value"]).map { ModelCatalog.Choice(id: $0, label: string(option["label"]) ?? $0) }
                    }
                } else if kind == "toggle", ["fast", "fastMode"].contains(key) {
                    result.fastKey = key
                }
            }
            // The catalog names the provider only for some harnesses.
            if result.provider == nil { result.provider = ModelCatalog.provider(of: result.harness) }
            return result
        }
        let accounts = objects(json["accounts"]).compactMap { item -> ModelCatalog.Account? in
            guard let id = string(item["id"]), let provider = string(item["provider"]) else { return nil }
            return ModelCatalog.Account(id: id, provider: provider, label: string(item["label"]) ?? "Account")
        }
        let access = objects(json["runtimeModes"]).compactMap { item in
            string(item["id"]).map { ModelCatalog.Choice(id: $0, label: ModelCatalog.accessLabel($0), hint: string(item["hint"]) ?? "") }
        }
        var settings: [String: String] = [:]
        for (key, value) in current["modelSettings"] as? Object ?? [:] { settings[key] = string(value) }
        let selected = ModelCatalog.provider(of: harness).flatMap { string((json["selectedAccounts"] as? Object)?[$0]) }
        let account = string(current["providerAccountId"]) ?? selected ?? objects(json["accounts"]).first {
            string($0["provider"]) == ModelCatalog.provider(of: harness) && $0["isDefault"] as? Bool == true
        }.flatMap { string($0["id"]) }
        return ModelCatalog(models: models, accounts: accounts, accessModes: access, harness: harness, model: model, settings: settings, access: string(current["runtimeMode"]) ?? "supervised", account: account)
    }

    /// The reply of `accounts.usage`: per account, its fullest meter.
    static func usage(_ json: Object) -> [String: AccountUsage] {
        var result: [String: AccountUsage] = [:]
        for (id, value) in json["accounts"] as? Object ?? [:] {
            let meters = objects((value as? Object)?["meters"])
            guard let full = meters.max(by: { (number($0["usedPercent"]) ?? 0) < (number($1["usedPercent"]) ?? 0) }) else { continue }
            result[id] = AccountUsage(usedPercent: Int((number(full["usedPercent"]) ?? 0).rounded()), reset: string(full["reset"]) ?? "")
        }
        return result
    }

    /// The reply of `commands.list`.
    static func commands(_ json: Object) -> [SlashItem] {
        objects(json["commands"]).compactMap { item in
            guard let id = string(item["id"]), let label = string(item["label"]) else { return nil }
            return SlashItem(
                id: id, isSkill: string(item["kind"]) == "skill", label: label, detail: string(item["detail"]) ?? "",
                isMode: item["mode"] as? Bool == true && id != "btw", active: item["active"] as? Bool == true,
                available: item["available"] as? Bool != false, reason: string(item["reason"])
            )
        }
    }

    /// `usageLimit` of a watch frame.
    static func usageLimit(_ json: Object) -> UsageLimit? {
        guard let token = string(json["token"]) else { return nil }
        return UsageLimit(
            token: token, resetsAt: date(json["resetsAt"]), resetLabel: string(json["resetLabel"]) ?? "",
            resumeAtReset: json["resumeAtReset"] as? Bool == true, canResume: json["canResume"] as? Bool == true,
            canAutoResume: json["canAutoResume"] as? Bool == true
        )
    }

    /// The name of the instance in a watch's `cloud` field.
    static func cloudInstance(_ json: Object) -> String? {
        switch string(json["kind"]) {
        case "codespace": "GitHub Codespace"
        case "sandbox": "Docker sandbox"
        case nil: nil
        default: "Cloud instance"
        }
    }

    /// The context meter of a session card; `nil` while there is nothing to measure.
    static func context(_ card: Object) -> ContextUse? {
        guard let used = number(card["contextUsed"]), let window = number(card["contextWindow"]), window > 0 else { return nil }
        return ContextUse(used: Int(used), window: Int(window), threshold: number(card["contextThreshold"]).map { Int($0) }, compactWindow: string(card["compactWindow"]))
    }
}
