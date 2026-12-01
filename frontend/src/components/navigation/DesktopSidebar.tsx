import { useRef, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { useDesktop } from '@/hooks/useDesktop'
import { useSidebarCollapsed } from '@/hooks/useSidebarCollapsed'
import { useAuth } from '@/hooks/useAuth'
import { useUrlParams } from '@/hooks/useUrlParams'
import { useOpenNavItem } from '@/hooks/useOpenNavItem'
import { buildNavModel, type MoreDrawerItem, type NavPrimaryCta } from '@/components/navigation/moreDrawerItems'
import { RepoQuickSwitchSheet } from '@/components/navigation/RepoQuickSwitchSheet'
import { DesktopSessionTree } from '@/components/navigation/DesktopSessionTree'
import {
  Sidebar,
  SidebarSection,
  SidebarItem,
} from '@/components/ui/sidebar'
import { FolderGit2 } from 'lucide-react'

const FOOTER_ITEM_KEYS = new Set(['home', 'settings', 'logout'])

export function DesktopSidebar() {
  const location = useLocation()
  const navigate = useNavigate()
  const { updateParams } = useUrlParams()
  const openNavItem = useOpenNavItem()
  const [collapsed, toggle] = useSidebarCollapsed()
  const [repoSwitcherOpen, setRepoSwitcherOpen] = useState(false)
  const { isAuthenticated, isLoading, logout } = useAuth()

  const isDesktop = useDesktop()

  // t77 stability: once authed, don't unmount the sidebar during background
  // session revalidation - a flicker mid-tap made sidebar clicks feel dead.
  const everAuthedRef = useRef(false)
  if (isAuthenticated && !isLoading) everAuthedRef.current = true
  if (!isAuthenticated && !everAuthedRef.current) {
    return null
  }

  if (!isDesktop) {
    return null
  }

  const { primary, items } = buildNavModel(location.pathname)

  const handleItemClick = (item: MoreDrawerItem) => {
    if (openNavItem(item)) return
    if (item.key === 'logout') {
      logout()
    } else if (item.key === 'settings') {
      updateParams((p) => {
        p.set('settings', 'open')
        p.set('settingsTab', 'account')
        p.delete('mobileTab')
      }, 'push')
    } else if (item.key === 'repos') {
      setRepoSwitcherOpen(true)
    }
  }

  const footerItems = items.filter((item) => FOOTER_ITEM_KEYS.has(item.key))
  // Standalone pages (VPS, All Schedules, ...) shown as links on every route.
  const navItems = items.filter((item) => item.to && !FOOTER_ITEM_KEYS.has(item.key) && item.key !== 'home')
  const collapsedItems: MoreDrawerItem[] = [
    footerItems[0],
    { key: 'repos', label: 'Repos', icon: FolderGit2 },
    ...navItems,
    ...footerItems.slice(1),
  ]

  const openNavTo = (item: MoreDrawerItem) => {
    if (item.to) navigate(item.to)
  }

  return (
    <>
      <Sidebar collapsed={collapsed} onToggle={toggle}>
        {primary.length > 0 && (
          <SidebarSection collapsed={collapsed}>
            {primary.map((item: NavPrimaryCta) => (
              <SidebarItem
                key={item.key}
                icon={item.icon}
                label={item.label}
                collapsed={collapsed}
                onClick={() => navigate(item.to)}
                asPrimary
                variant={item.variant}
              />
            ))}
          </SidebarSection>
        )}

        {collapsed ? (
          <div className="flex flex-col gap-1 p-2 pt-0">
            {collapsedItems.map((item: MoreDrawerItem) => (
              <SidebarItem
                key={item.key}
                icon={item.icon}
                label={item.label}
                collapsed={collapsed}
                onClick={() => (item.to && item.key !== 'repos' ? openNavTo(item) : handleItemClick(item))}
                danger={item.danger}
              />
            ))}
          </div>
        ) : (
          <>
            {navItems.length > 0 && (
              <section aria-label="Workspace" className="border-t border-border">
                <h2 className="px-3 py-1.5 text-xs font-medium uppercase tracking-wider text-muted-foreground">Workspace</h2>
                <div className="flex flex-col gap-0.5 px-2 pb-2">
                  {navItems.map((item: MoreDrawerItem) => (
                    <SidebarItem
                      key={item.key}
                      icon={item.icon}
                      label={item.label}
                      collapsed={false}
                      active={location.pathname === item.to}
                      onClick={() => openNavTo(item)}
                    />
                  ))}
                </div>
              </section>
            )}
            <section aria-label="Sessions" className="flex min-h-0 flex-1 flex-col border-t border-border">
              <h2 className="px-3 py-1.5 text-xs font-medium uppercase tracking-wider text-muted-foreground">Sessions</h2>
              <DesktopSessionTree />
            </section>

            <div className="flex gap-1 border-t border-border p-2">
              {footerItems.map((item: MoreDrawerItem) => (
                <SidebarItem
                  key={item.key}
                  icon={item.icon}
                  label={item.label}
                  collapsed
                  onClick={() => handleItemClick(item)}
                  danger={item.danger}
                />
              ))}
            </div>
          </>
        )}
      </Sidebar>

      <RepoQuickSwitchSheet
        isOpen={repoSwitcherOpen}
        onClose={() => setRepoSwitcherOpen(false)}
      />
    </>
  )
}
