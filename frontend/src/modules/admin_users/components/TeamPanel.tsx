import { useEffect, useMemo, useState } from "react";

import {
  confirmMfaEnrollment,
  disableMfa,
  requestMfaStatus,
  startMfaEnrollment
} from "../../auth/api/authApi";
import { assignableRolesForActor, canManageAdminUser } from "../../../app/adminHelpers";
import type { AdminMfaEnrollmentStart } from "../../auth/types";
import type { PermissionsPayload, Role } from "../../permissions/types";
import { ConfirmModal } from "../../../shared/components/ConfirmModal";
import { ManagementTable } from "../../../shared/components/ManagementTable";
import {
  RecordForm,
  type RecordFormField,
  RecordModal
} from "../../../shared/components/RecordModal";
import { useNotifications } from "../../../shared/notifications";
import type {
  AdminResetPasswordInput,
  AdminUser,
  CreateAdminUserInput,
  SetAdminUserActiveInput,
  UpdateAdminUserProfileInput
} from "../types";

type CreateUserFormState = {
  username: string;
  display_name: string;
  password: string;
  role_id: string;
};

type EditProfileFormState = {
  display_name: string;
  role_id: string;
};

type ResetPasswordFormState = {
  new_password: string;
};

type TeamPanelProps = {
  actorRoleId?: number | null;
  canCreate: boolean;
  canResetMfa?: boolean;
  canUpdate: boolean;
  currentUserId: number;
  demoMode?: boolean;
  mfaStatusVersion?: number;
  onCreateUser: (input: CreateAdminUserInput) => Promise<AdminUser>;
  onMfaChanged?: () => void;
  onResetUserMfa?: (userId: number) => Promise<void>;
  onResetUserPassword: (userId: number, input: AdminResetPasswordInput) => Promise<void>;
  onSetUserActive: (userId: number, input: SetAdminUserActiveInput) => Promise<AdminUser>;
  onUpdateUserProfile: (userId: number, input: UpdateAdminUserProfileInput) => Promise<AdminUser>;
  permissions?: PermissionsPayload | null;
  roles: Role[];
  users: AdminUser[];
};

function emptyCreateUserForm(roles: Role[]): CreateUserFormState {
  return {
    username: "",
    display_name: "",
    password: "",
    role_id: String(roles[0]?.id ?? "")
  };
}

function editProfileFormFromUser(user: AdminUser): EditProfileFormState {
  return {
    display_name: user.display_name,
    role_id: String(user.role_id)
  };
}

function createUserFields(roles: Role[]): RecordFormField<CreateUserFormState>[] {
  return [
    {
      name: "username",
      label: "Username",
      autoComplete: "username",
      required: true,
      minLength: 3,
      placeholder: "j.smith"
    },
    {
      name: "display_name",
      label: "Display name",
      required: true,
      minLength: 2,
      placeholder: "Jamie Smith"
    },
    {
      name: "password",
      label: "Temporary password",
      type: "password",
      autoComplete: "new-password",
      required: true,
      minLength: 8
    },
    {
      name: "role_id",
      label: "Role",
      type: "select",
      options: roles.map((role) => ({ label: role.name, value: String(role.id) }))
    }
  ];
}

function editProfileFields(
  roles: Role[],
  roleLocked: boolean
): RecordFormField<EditProfileFormState>[] {
  return [
    {
      name: "display_name",
      label: "Display name",
      required: true,
      minLength: 2
    },
    {
      name: "role_id",
      label: "Role",
      type: "select",
      disabled: roleLocked,
      options: roles.map((role) => ({ label: role.name, value: String(role.id) }))
    }
  ];
}

const resetPasswordFields: RecordFormField<ResetPasswordFormState>[] = [
  {
    name: "new_password",
    label: "New password",
    type: "password",
    autoComplete: "new-password",
    required: true,
    minLength: 8
  }
];

type MfaCardProps = { onChanged: () => void; statusVersion?: number };

/// Self-contained "my account security" card: enrollment, recovery codes and disable all act on
/// the signed-in identity server-side, so the card needs no user selection or extra props.
export function MfaCard({ onChanged, statusVersion = 0 }: MfaCardProps) {
  const { notify, notifyError } = useNotifications();
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [enrollment, setEnrollment] = useState<AdminMfaEnrollmentStart | null>(null);
  const [recoveryCodes, setRecoveryCodes] = useState<string[] | null>(null);
  const [copiedCodes, setCopiedCodes] = useState(false);
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [isBusy, setIsBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const status = await requestMfaStatus();
        if (!cancelled) {
          setEnabled(status.enabled);
          if (status.enabled) {
            setEnrollment(null);
          }
        }
      } catch (error) {
        if (!cancelled) notifyError(error as Error, { operation: "mfa-status", scope: "team-mfa" });
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [notifyError, statusVersion]);

  const handleStartEnrollment = async () => {
    if (!password) return;
    setIsBusy(true);
    try {
      const started = await startMfaEnrollment(password);
      setEnrollment(started);
      setPassword("");
    } catch (error) {
      notifyError(error, { operation: "mfa-enroll", scope: "team-mfa" });
    } finally {
      setIsBusy(false);
    }
  };

  const handleConfirm = async () => {
    if (!code.trim()) return;
    setIsBusy(true);
    try {
      const result = await confirmMfaEnrollment(code.trim());
      setEnrollment(null);
      setCopiedCodes(false);
      setRecoveryCodes(result.recovery_codes);
      setEnabled(true);
      setCode("");
      notify({
        severity: "success",
        title: "Authenticator enabled",
        message: "Save your recovery codes somewhere safe.",
        scope: "team-mfa"
      });
      onChanged();
    } catch (error) {
      notifyError(error, { operation: "mfa-confirm", scope: "team-mfa" });
    } finally {
      setIsBusy(false);
    }
  };

  const handleDisable = async () => {
    const trimmed = code.trim();
    if (!password || !trimmed) return;
    setIsBusy(true);
    try {
      const isTotpCode = /^\d{6}$/.test(trimmed);
      await disableMfa(
        isTotpCode ? { password, code: trimmed } : { password, recovery_code: trimmed }
      );
      setEnabled(false);
      setPassword("");
      setCode("");
      notify({
        severity: "success",
        title: "Authenticator disabled",
        message: "Sign-ins now need only the password.",
        scope: "team-mfa"
      });
      onChanged();
    } catch (error) {
      notifyError(error, { operation: "mfa-disable", scope: "team-mfa" });
    } finally {
      setIsBusy(false);
    }
  };

  const handleCopyRecoveryCodes = async () => {
    if (!recoveryCodes || recoveryCodes.length === 0) {
      return;
    }

    if (!navigator.clipboard?.writeText) {
      notify({
        severity: "warning",
        title: "Clipboard unavailable",
        message: "Copy these recovery codes manually before dismissing.",
        scope: "team-mfa",
        dedupeKey: "team-mfa:copy:unavailable"
      });
      return;
    }

    try {
      await navigator.clipboard.writeText(recoveryCodes.join("\n"));
      setCopiedCodes(true);
      notify({
        severity: "success",
        title: "Recovery codes copied",
        message: "Store your single-use recovery codes somewhere safe.",
        scope: "team-mfa",
        dedupeKey: "team-mfa:copy:success"
      });
    } catch (error) {
      notifyError(error, {
        operation: "copy recovery codes",
        scope: "team-mfa",
        dedupeKey: "team-mfa:copy:error"
      });
    }
  };

  return (
    <section className="dashboard-card team-mfa-card">
      <p className="eyebrow">My sign-in security</p>
      <h4>Two-factor authentication</h4>
      {enabled === null ? (
        <p>Checking authenticator status...</p>
      ) : recoveryCodes ? (
        <>
          <p className="catalog-feedback warning">
            Save these single-use recovery codes now — they are shown only once.
          </p>
          <ul className="team-mfa-codes">
            {recoveryCodes.map((item) => (
              <li key={item}>
                <code>{item}</code>
              </li>
            ))}
          </ul>
          <div className="form-actions split-actions">
            <button
              className="solid-button"
              onClick={() => void handleCopyRecoveryCodes()}
              type="button"
            >
              {copiedCodes ? "Copied recovery codes" : "Copy recovery codes"}
            </button>
            <button
              className="outline-button"
              onClick={() => {
                setCopiedCodes(false);
                setRecoveryCodes(null);
              }}
              type="button"
            >
              I saved my recovery codes
            </button>
          </div>
        </>
      ) : enrollment ? (
        <>
          <ol className="team-mfa-steps">
            <li>Add the account in your authenticator app using this secret:</li>
          </ol>
          <p className="team-mfa-secret">
            <code>{enrollment.secret_base32}</code>
          </p>
          <label className="admin-field">
            Enter the six-digit code to confirm
            <input
              inputMode="numeric"
              onChange={(event) => setCode(event.target.value)}
              value={code}
            />
          </label>
          <div className="form-actions split-actions">
            <button
              className="solid-button"
              disabled={isBusy || !code.trim()}
              onClick={() => void handleConfirm()}
              type="button"
            >
              Confirm and enable
            </button>
            <button
              className="outline-button"
              disabled={isBusy}
              onClick={() => {
                setEnrollment(null);
                setCode("");
              }}
              type="button"
            >
              Cancel
            </button>
          </div>
        </>
      ) : enabled ? (
        <>
          <p>Your account requires an authenticator code at every sign-in.</p>
          <label className="admin-field">
            Current password
            <input
              autoComplete="current-password"
              onChange={(event) => setPassword(event.target.value)}
              type="password"
              value={password}
            />
          </label>
          <label className="admin-field">
            Authenticator or recovery code
            <input
              autoComplete="one-time-code"
              onChange={(event) => setCode(event.target.value)}
              placeholder="6-digit code or recovery code"
              value={code}
            />
          </label>
          <div className="form-actions">
            <button
              className="solid-button"
              disabled={isBusy || !password || !code}
              onClick={() => void handleDisable()}
              type="button"
            >
              Disable two-factor authentication
            </button>
          </div>
        </>
      ) : (
        <>
          <p>Add an authenticator app so sign-ins need a rotating six-digit code.</p>
          <label className="admin-field">
            Confirm current password
            <input
              autoComplete="current-password"
              onChange={(event) => setPassword(event.target.value)}
              type="password"
              value={password}
            />
          </label>
          <div className="form-actions">
            <button
              className="solid-button"
              disabled={isBusy || !password}
              onClick={() => void handleStartEnrollment()}
              type="button"
            >
              Set up authenticator
            </button>
          </div>
        </>
      )}
    </section>
  );
}

export function TeamPanel({
  actorRoleId,
  canCreate,
  canResetMfa = false,
  canUpdate,
  currentUserId,
  demoMode = false,
  mfaStatusVersion = 0,
  onCreateUser,
  onMfaChanged,
  onResetUserMfa,
  onResetUserPassword,
  onSetUserActive,
  onUpdateUserProfile,
  permissions = null,
  roles,
  users
}: TeamPanelProps) {
  const { notify, notifyError } = useNotifications();
  const assignableRoles = useMemo(
    () =>
      permissions && actorRoleId !== undefined
        ? assignableRolesForActor(permissions, actorRoleId)
        : roles,
    [actorRoleId, permissions, roles]
  );
  const [createForm, setCreateForm] = useState<CreateUserFormState>(() =>
    emptyCreateUserForm(assignableRoles)
  );
  const [editForm, setEditForm] = useState<EditProfileFormState>({ display_name: "", role_id: "" });
  const [resetForm, setResetForm] = useState<ResetPasswordFormState>({ new_password: "" });
  const [editingUserId, setEditingUserId] = useState<number | null>(null);
  const [resettingUserId, setResettingUserId] = useState<number | null>(null);
  const [isCreateOpen, setIsCreateOpen] = useState(false);
  const [isEditOpen, setIsEditOpen] = useState(false);
  const [isResetOpen, setIsResetOpen] = useState(false);
  const [isSavingCreate, setIsSavingCreate] = useState(false);
  const [isSavingEdit, setIsSavingEdit] = useState(false);
  const [isSavingReset, setIsSavingReset] = useState(false);
  const [togglingUserId, setTogglingUserId] = useState<number | null>(null);
  const [pendingToggleUser, setPendingToggleUser] = useState<AdminUser | null>(null);
  const [resettingMfaUserId, setResettingMfaUserId] = useState<number | null>(null);
  const [pendingResetMfaUser, setPendingResetMfaUser] = useState<AdminUser | null>(null);

  const roleNameById = useMemo(() => new Map(roles.map((role) => [role.id, role.name])), [roles]);
  const editingUser =
    editingUserId === null ? null : (users.find((user) => user.id === editingUserId) ?? null);
  const resettingUser =
    resettingUserId === null ? null : (users.find((user) => user.id === resettingUserId) ?? null);

  const openCreate = () => {
    setCreateForm(emptyCreateUserForm(assignableRoles));
    setIsCreateOpen(true);
  };

  const closeCreate = () => {
    setIsCreateOpen(false);
  };

  const openEdit = (user: AdminUser) => {
    setEditingUserId(user.id);
    setEditForm(editProfileFormFromUser(user));
    setIsEditOpen(true);
  };

  const closeEdit = () => {
    setIsEditOpen(false);
    setEditingUserId(null);
  };

  const openReset = (user: AdminUser) => {
    setResettingUserId(user.id);
    setResetForm({ new_password: "" });
    setIsResetOpen(true);
  };

  const closeReset = () => {
    setIsResetOpen(false);
    setResettingUserId(null);
  };

  const handleCreateUser = async () => {
    if (!canCreate) {
      notify({
        severity: "error",
        title: "Admin user not created",
        message: "The active role cannot create admin users.",
        scope: "admin-users",
        dedupeKey: "admin-users:create:permission"
      });
      return;
    }

    setIsSavingCreate(true);

    try {
      const user = await onCreateUser({
        username: createForm.username.trim(),
        display_name: createForm.display_name.trim(),
        password: createForm.password,
        role_id: Number(createForm.role_id)
      });

      closeCreate();
      notify({
        severity: "success",
        title: "Admin user created",
        message: `${user.display_name} was created successfully.`,
        scope: "admin-users",
        dedupeKey: `admin-users:${user.id}:create:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "create admin user",
        scope: "admin-users",
        dedupeKey: "admin-users:create:error"
      });
    } finally {
      setIsSavingCreate(false);
    }
  };

  const handleUpdateProfile = async () => {
    if (!editingUserId || !canUpdate) {
      notify({
        severity: "error",
        title: "Admin user not updated",
        message: "The active role cannot update admin users.",
        scope: "admin-users",
        dedupeKey: "admin-users:update:permission"
      });
      return;
    }

    setIsSavingEdit(true);

    try {
      const user = await onUpdateUserProfile(editingUserId, {
        display_name: editForm.display_name.trim(),
        role_id: Number(editForm.role_id)
      });
      closeEdit();
      notify({
        severity: "success",
        title: "Admin user updated",
        message: `${user.display_name} was updated successfully.`,
        scope: "admin-users",
        dedupeKey: `admin-users:${user.id}:update:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "update admin user",
        scope: "admin-users",
        dedupeKey: `admin-users:${editingUserId}:update:error`
      });
    } finally {
      setIsSavingEdit(false);
    }
  };

  const handleResetPassword = async () => {
    if (!resettingUserId || !canUpdate) {
      notify({
        severity: "error",
        title: "Password not reset",
        message: "The active role cannot reset admin passwords.",
        scope: "admin-users",
        dedupeKey: "admin-users:password:permission"
      });
      return;
    }

    setIsSavingReset(true);

    try {
      await onResetUserPassword(resettingUserId, { new_password: resetForm.new_password });
      const name = resettingUser?.display_name ?? "The user";
      closeReset();
      notify({
        severity: "success",
        title: "Password reset",
        message: `${name}'s password was reset successfully.`,
        scope: "admin-users",
        dedupeKey: `admin-users:${resettingUserId}:password:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "reset admin password",
        scope: "admin-users",
        dedupeKey: `admin-users:${resettingUserId}:password:error`
      });
    } finally {
      setIsSavingReset(false);
    }
  };

  const requestToggleActive = (user: AdminUser) => {
    if (!canUpdate || user.id === currentUserId) {
      return;
    }

    setPendingToggleUser(user);
  };

  const confirmToggleActive = async () => {
    if (!pendingToggleUser || !canUpdate || pendingToggleUser.id === currentUserId) {
      return;
    }

    const user = pendingToggleUser;
    const nextActive = !user.is_active;
    setTogglingUserId(user.id);

    try {
      await onSetUserActive(user.id, { is_active: nextActive });
      notify({
        severity: "success",
        title: nextActive ? "Admin user reactivated" : "Admin user deactivated",
        message: `${user.display_name} was ${nextActive ? "reactivated" : "deactivated"} successfully.`,
        scope: "admin-users",
        dedupeKey: `admin-users:${user.id}:active:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "change admin user status",
        scope: "admin-users",
        dedupeKey: `admin-users:${user.id}:active:error`
      });
    } finally {
      setTogglingUserId(null);
      setPendingToggleUser(null);
    }
  };

  const confirmResetMfa = async () => {
    if (!pendingResetMfaUser || !canResetMfa || !onResetUserMfa) {
      return;
    }

    const user = pendingResetMfaUser;
    setResettingMfaUserId(user.id);

    try {
      await onResetUserMfa(user.id);
      notify({
        severity: "success",
        title: "Admin MFA reset",
        message: `Two-factor authentication was cleared for ${user.display_name}.`,
        scope: "admin-users",
        dedupeKey: `admin-users:${user.id}:mfa-reset:success`
      });
    } catch (error) {
      notifyError(error, {
        operation: "reset admin user MFA",
        scope: "admin-users",
        dedupeKey: `admin-users:${user.id}:mfa-reset:error`
      });
    } finally {
      setResettingMfaUserId(null);
      setPendingResetMfaUser(null);
    }
  };

  const userColumns = [
    {
      key: "name",
      label: "User",
      sortValue: (user: AdminUser) => user.display_name,
      render: (user: AdminUser) => (
        <div className="table-cell-main">
          <strong>{user.display_name}</strong>
          <span>{user.username}</span>
        </div>
      )
    },
    {
      key: "role",
      label: "Role",
      sortValue: (user: AdminUser) => roleNameById.get(user.role_id) ?? "",
      render: (user: AdminUser) => roleNameById.get(user.role_id) ?? "Unknown role"
    },
    {
      key: "status",
      label: "Status",
      sortValue: (user: AdminUser) => user.is_active,
      render: (user: AdminUser) => (
        <div className="management-action-stack">
          <span className={`status-pill ${user.is_active ? "live" : ""}`}>
            {user.is_active ? "Active" : "Deactivated"}
          </span>
          {user.id === currentUserId ? <span className="status-pill">(You)</span> : null}
        </div>
      )
    },
    {
      key: "actions",
      label: "Actions",
      align: "right" as const,
      render: (user: AdminUser) => {
        const canManageTarget =
          permissions && actorRoleId !== undefined
            ? canManageAdminUser(permissions, actorRoleId, user.role_id)
            : true;
        const canEditTarget = canUpdate && (user.id === currentUserId || canManageTarget);
        const canResetTargetPassword = canUpdate && user.id !== currentUserId && canManageTarget;
        const canToggleTargetActive = canUpdate && user.id !== currentUserId && canManageTarget;
        return (
          <div className="management-action-stack">
            <button
              className="outline-button table-action"
              disabled={!canEditTarget}
              onClick={() => openEdit(user)}
              type="button"
            >
              Edit
            </button>
            <button
              className="outline-button table-action"
              disabled={!canResetTargetPassword}
              onClick={() => openReset(user)}
              type="button"
            >
              Reset Password
            </button>
            {canResetMfa && onResetUserMfa ? (
              <button
                className="outline-button table-action"
                disabled={resettingMfaUserId === user.id || user.id === currentUserId}
                onClick={() => setPendingResetMfaUser(user)}
                type="button"
              >
                {resettingMfaUserId === user.id ? "Resetting..." : "Reset MFA"}
              </button>
            ) : null}
            <button
              className={`outline-button table-action ${user.is_active ? "danger-button" : ""}`}
              disabled={!canToggleTargetActive || togglingUserId === user.id}
              onClick={() => requestToggleActive(user)}
              type="button"
            >
              {togglingUserId === user.id
                ? "Saving..."
                : user.is_active
                  ? "Deactivate"
                  : "Activate"}
            </button>
          </div>
        );
      }
    }
  ];

  return (
    <article className="dashboard-panel">
      <div className="panel-header">
        <div>
          <p className="eyebrow">Team</p>
          <h3>Admin users</h3>
        </div>
        <span className={`status-pill ${canCreate || canUpdate ? "live" : ""}`}>
          {canCreate || canUpdate ? "Writable" : "Read only"}
        </span>
      </div>

      {!demoMode ? (
        <MfaCard onChanged={onMfaChanged ?? (() => undefined)} statusVersion={mfaStatusVersion} />
      ) : null}

      <div className="record-toolbar">
        <button
          className="solid-button"
          disabled={!canCreate || assignableRoles.length === 0}
          onClick={openCreate}
          type="button"
        >
          Invite Admin User
        </button>
      </div>

      <ManagementTable
        columns={userColumns}
        emptyMessage="No admin users have been created yet."
        getRowKey={(user) => user.id}
        getSearchText={(user) =>
          [
            user.display_name,
            user.username,
            roleNameById.get(user.role_id) ?? "",
            user.is_active ? "active" : "deactivated",
            user.id === currentUserId ? "you" : ""
          ]
            .filter(Boolean)
            .join(" ")
        }
        initialSortKey="name"
        rows={users}
        searchPlaceholder="Search staff by name, username, role, or status..."
        tableLabel="Admin user management table"
      />

      <RecordModal
        eyebrow="New admin user"
        isBusy={isSavingCreate}
        isOpen={isCreateOpen}
        onClose={closeCreate}
        statusLabel={canCreate ? "Writable" : "Read only"}
        statusTone={canCreate ? "live" : undefined}
        title="Invite a staff member"
      >
        <RecordForm
          disabled={!canCreate || assignableRoles.length === 0}
          fields={createUserFields(assignableRoles)}
          isSubmitting={isSavingCreate}
          onCancel={closeCreate}
          onChange={setCreateForm}
          onSubmit={() => void handleCreateUser()}
          submitLabel="Create User"
          values={createForm}
        />
      </RecordModal>

      <RecordModal
        eyebrow="Editing admin user"
        isBusy={isSavingEdit}
        isOpen={isEditOpen}
        onClose={closeEdit}
        statusLabel={canUpdate ? "Writable" : "Read only"}
        statusTone={canUpdate ? "live" : undefined}
        title={editingUser?.display_name ?? "Edit admin user"}
      >
        <RecordForm
          disabled={!canUpdate}
          fields={editProfileFields(
            editingUser && !assignableRoles.some((role) => role.id === editingUser.role_id)
              ? [...roles.filter((role) => role.id === editingUser.role_id), ...assignableRoles]
              : assignableRoles,
            editingUserId === currentUserId
          )}
          isSubmitting={isSavingEdit}
          onCancel={closeEdit}
          onChange={setEditForm}
          onSubmit={() => void handleUpdateProfile()}
          submitLabel="Save Changes"
          values={editForm}
        />
      </RecordModal>

      <RecordModal
        eyebrow="Reset password"
        isBusy={isSavingReset}
        isOpen={isResetOpen}
        onClose={closeReset}
        statusLabel={canUpdate ? "Writable" : "Read only"}
        statusTone={canUpdate ? "live" : undefined}
        title={resettingUser?.display_name ?? "Reset password"}
      >
        <RecordForm
          disabled={!canUpdate}
          fields={resetPasswordFields}
          isSubmitting={isSavingReset}
          onCancel={closeReset}
          onChange={setResetForm}
          onSubmit={() => void handleResetPassword()}
          submitLabel="Reset Password"
          values={resetForm}
        />
      </RecordModal>

      <ConfirmModal
        confirmLabel={pendingToggleUser?.is_active ? "Deactivate user" : "Reactivate user"}
        eyebrow="Team access"
        isConfirming={pendingToggleUser !== null && togglingUserId === pendingToggleUser.id}
        isOpen={pendingToggleUser !== null}
        message={
          pendingToggleUser
            ? pendingToggleUser.is_active
              ? `Deactivate ${pendingToggleUser.display_name}? They will be signed out immediately.`
              : `Reactivate ${pendingToggleUser.display_name}? They will regain admin console access.`
            : ""
        }
        onCancel={() => {
          if (togglingUserId === null) {
            setPendingToggleUser(null);
          }
        }}
        onConfirm={confirmToggleActive}
        title={
          pendingToggleUser
            ? pendingToggleUser.is_active
              ? `Deactivate ${pendingToggleUser.display_name}?`
              : `Reactivate ${pendingToggleUser.display_name}?`
            : "Update user status"
        }
        tone={pendingToggleUser?.is_active ? "danger" : "warning"}
      />

      <ConfirmModal
        confirmLabel="Reset MFA"
        eyebrow="Team security"
        isConfirming={pendingResetMfaUser !== null && resettingMfaUserId === pendingResetMfaUser.id}
        isOpen={pendingResetMfaUser !== null}
        message={
          pendingResetMfaUser
            ? `Remove authenticator enrollment and recovery codes for ${pendingResetMfaUser.display_name}? They will be able to sign in with their password until re-enrolling.`
            : ""
        }
        onCancel={() => {
          if (resettingMfaUserId === null) {
            setPendingResetMfaUser(null);
          }
        }}
        onConfirm={confirmResetMfa}
        title={
          pendingResetMfaUser ? `Reset MFA for ${pendingResetMfaUser.display_name}?` : "Reset MFA"
        }
        tone="warning"
      />
    </article>
  );
}
