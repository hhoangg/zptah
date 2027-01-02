import Foundation
import ZptahUI

/// `device.selection`: what this phone sees of the computer (web/protocol/src/methods.ts).
extension Wire {
    /// `workspace` gives the folder of a shared project. An older computer lists no `available`: then only what is
    /// shared can be shown, from the workspace.
    public static func selection(_ json: [String: Any], workspace: [String: Any]) -> PhoneSelection {
        let listed = workspace["projects"] as? [[String: Any]] ?? []
        let paths = Dictionary(listed.compactMap { project in (project["id"] as? String).flatMap { id in (project["path"] as? String).map { (id, $0) } } }, uniquingKeysWith: { first, _ in first })
        let available = json["available"] as? [String: Any]

        func items(_ key: String, notes: [String: String]) -> [PhoneSelection.Item] {
            if let available {
                return (available[key] as? [[String: Any]] ?? []).compactMap { item in
                    let shared = item["shared"] as? Bool == true
                    guard let name = item["name"] as? String, let id = (shared ? item["id"] : nil) as? String ?? item["ref"] as? String else { return nil }
                    // A shared item without an id cannot be named in a change.
                    if shared, item["id"] as? String == nil { return nil }
                    return PhoneSelection.Item(id: id, name: name, note: shared ? notes[id] : nil, shared: shared)
                }
            }
            return (workspace[key] as? [[String: Any]] ?? []).compactMap { item in
                guard let id = item["id"] as? String, let name = item["name"] as? String else { return nil }
                return PhoneSelection.Item(id: id, name: name, note: notes[id], shared: true)
            }
        }
        return PhoneSelection(projects: items("projects", notes: paths), monos: items("monos", notes: [:]),
                              grantedProjects: json["projects"] as? [String], grantedMonos: json["monos"] as? [String])
    }

    /// The parameters that only take away from what is granted; empty when nothing changes. A group that did not
    /// change is left out, and granted ids the computer does not list now stay granted.
    public static func narrowing(_ selection: PhoneSelection) -> [String: Any] {
        var params: [String: Any] = [:]
        func narrow(_ key: String, _ items: [PhoneSelection.Item], granted: [String]?, keepsAll: Bool) {
            let picked = items.filter { $0.picked && $0.shared }.map(\.id)
            if granted == nil, keepsAll { return }
            let unseen = (granted ?? []).filter { id in !items.contains { $0.id == id } }
            let keep = picked + unseen
            if let granted, Set(granted) == Set(keep) { return }
            params[key] = keep
        }
        let projects = selection.projects, monos = selection.monos
        narrow("projects", projects, granted: selection.grantedProjects,
               keepsAll: selection.shareNewProjects && projects.allSatisfy { $0.picked || !$0.shared })
        narrow("monos", monos, granted: selection.grantedMonos, keepsAll: monos.allSatisfy { $0.picked || !$0.shared })
        return params
    }
}
