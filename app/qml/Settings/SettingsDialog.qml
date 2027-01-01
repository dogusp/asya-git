pragma ComponentBehavior: Bound

import QtQuick
import AsyaForGit

// "Settings". Every change counts at once; only name and email have a "Save".
SettingsFrame {
    title: "Settings"
    pages: [
        { key: "accounts", text: "Accounts", page: accounts },
        { key: "integrations", text: "Integrations", page: integrations },
        { key: "git", text: "Git", page: git },
        { key: "appearance", text: "Appearance", page: appearance },
        { key: "notifications", text: "Notifications", page: notifications },
        { key: "prompts", text: "Prompts", page: prompts },
        { key: "advanced", text: "Advanced", page: advanced },
        { key: "accessibility", text: "Accessibility", page: accessibility }
    ]

    Component { id: accounts; AccountsPage {} }
    Component { id: git; GitPage {} }
    Component {
        id: integrations

        Column {
            spacing: Theme.space20

            ProgramSetting { width: parent.width; kind: "editor"; title: "Editor" }
            ProgramSetting { width: parent.width; kind: "terminal"; title: "Terminal" }
        }
    }
    Component {
        id: appearance

        Column {
            ChoiceRow { key: "theme"; title: "Theme"; choices: ["As the system", "Light", "Dark"] }
            ChoiceRow { key: "accent"; title: "Accent"; note: "Buttons, links and marks"; choices: ["As the system", "Blue", "Purple", "Pink", "Red", "Orange", "Yellow", "Green", "Graphite"] }
            ChoiceRow { key: "textSize"; title: "Text size"; note: "In per cent of the usual one"; choices: values.map(value => value + " %"); values: [90, 100, 110, 125, 150, 175, 200] }
            ChoiceRow { key: "tabWidth"; title: "Width of a tab"; note: "In letters, where files are shown"; choices: values.map(value => String(value)); values: [1, 2, 3, 4, 6, 8, 12, 16] }
            ChoiceRow { key: "dates"; title: "Dates"; choices: ["4 minutes ago", "Date and time"] }
            SwitchRow { key: "worktreesInToolbar"; title: "Worktrees in the toolbar"; note: "Between repository and branch" }
            SwitchRow { key: "sideBySide"; title: "Changes side by side"; note: "The old file on the left, the new one on the right" }
            SwitchRow { key: "wrapLines"; title: "Wrap long lines" }
            SwitchRow { key: "hideWhitespace"; title: "Hide changes of nothing but whitespace" }
        }
    }
    Component {
        id: notifications

        Column {
            SwitchRow { id: all; key: "notifications"; title: "Notifications"; note: "While the window is not looked at" }
            SwitchRow { enabled: all.on; key: "notifyChecks"; title: "Checks that failed"; note: "On your pull requests" }
            SwitchRow { enabled: all.on; key: "notifyReviews"; title: "Reviews"; note: "Of your pull requests" }
            SwitchRow { enabled: all.on; key: "notifyComments"; title: "Comments"; note: "On your pull requests" }
        }
    }
    Component {
        id: prompts

        Column {
            Label { width: parent.width; tone: Label.Soft; wrapMode: Text.Wrap; text: "Ask before…" }
            SwitchRow { key: "askRemove"; title: "Removing a repository from the list" }
            SwitchRow { key: "askDiscard"; title: "Discarding changes"; note: "They go to the " + Session.trash + ". What can't go there is always asked about." }
            SwitchRow { key: "askDiscardStash"; title: "Discarding stashed changes" }
            SwitchRow { key: "askCheckOut"; title: "Checking out a commit" }
            SwitchRow { key: "askForcePush"; title: "Replacing commits at the remote" }
            SwitchRow { key: "askUndo"; title: "Undoing a commit" }
            SwitchRow { key: "askReplaceMessage"; title: "Writing over a message that was begun" }
            SwitchRow { key: "askHiddenFiles"; title: "Committing files that the filter hides" }
            ChoiceRow { key: "changesOnSwitch"; title: "Changes when the branch is switched"; choices: ["Ask", "Leave them on the branch", "Bring them along"] }
            SwitchRow { key: "warnOfLongSummary"; title: "Say when a summary is long"; note: "Services cut it off" }
        }
    }
    Component {
        id: advanced

        Column {
            SwitchRow { key: "backgroundFetch"; title: "Fetch now and then"; note: "So that new commits at the remote are seen" }
            SwitchRow { key: "stateInList"; title: "State in the list of repositories"; note: "Open changes, and commits to push and pull" }
            SwitchRow { key: "lookForNewVersion"; title: "Look for new versions"; note: "Asks the page of the project, and sends nothing about you" }
            SwitchRow { key: "detailedLog"; title: "Detailed log"; note: "To find an error with. It names files, branches and addresses, never a password or a token." }
        }
    }
    Component {
        id: accessibility

        Column {
            SwitchRow { key: "underlineLinks"; title: "Underline links" }
            SwitchRow { key: "marksInDiff"; title: "Check marks beside chosen lines"; note: "Not only their colour" }
            ChoiceRow { key: "motion"; title: "Motion"; choices: ["As the system", "Reduced", "Full"] }
        }
    }
}
