//! A project's Home folder (ADR 0008), decided in one place: where its
//! start and stop commands run, whether it holds the shared project file,
//! and which team settings apply to it.

use std::path::{Path, PathBuf};

use super::{Project, shared, team};
use crate::{common_dir, home_dir};

/// The Home folder of `project` (see `dir`), `None` without a workspace.
pub fn of(project: &Project) -> Option<PathBuf> {
    (!project.workspaces.is_empty()).then(|| dir(project))
}

/// Where `project`'s commands run, its Home folder: the repository or
/// folder with a shared file or team settings holding the most of its
/// workspaces, else the folder holding all its workspaces, else its first
/// workspace's, else the user's home.
pub fn dir(project: &Project) -> PathBuf {
    let dirs: Vec<&Path> = project.workspaces.iter().map(|w| w.dir.as_path()).collect();
    if let Some(home) = among(&dirs, marked) {
        return home;
    }
    common_dir(&dirs)
        .filter(|dir| dir.parent().is_some() && dir.is_dir())
        .or_else(|| dirs.first().map(|dir| dir.to_path_buf()))
        .or_else(home_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The folder whose team settings apply at `dir`: the nearest from `dir`
/// up holding `team::FILE`, else `dir`. A project's Home and a feature's
/// root under it find the same team this way.
pub fn team_dir(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find(|up| up.join(team::FILE).is_file())
        .unwrap_or(dir)
        .to_path_buf()
}

/// Whether `dir` can be a Home: it holds a shared file, team settings or a
/// git repository.
fn marked(dir: &Path) -> bool {
    dir.join(shared::FILE).is_file() || dir.join(team::FILE).is_file() || dir.join(".git").exists()
}

/// The marked folder holding the most of `dirs`, from each one up; `None`
/// without one. Not the folder all share: a side elsewhere (`~`) would
/// take that past the project.
fn among(dirs: &[&Path], marked: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut best: Option<(usize, usize, &Path)> = None;
    for dir in dirs {
        for up in dir.ancestors().filter(|up| up.parent().is_some()) {
            if !marked(up) {
                continue;
            }
            let held = dirs.iter().filter(|d| d.starts_with(up)).count();
            let depth = up.components().count();
            // More held wins; then the one nearer the root.
            if best.is_none_or(|(h, d, _)| held > h || (held == h && depth < d)) {
                best = Some((held, depth, up));
            }
        }
    }
    best.map(|(_, _, dir)| dir.to_path_buf())
}

/// The shown project's Home and whether it holds a shared file, asked
/// again only once its workspaces' folders change or `forget` is called
/// (the file came or went).
#[derive(Default)]
pub struct Shown(Option<(Vec<PathBuf>, Option<HomeFile>)>);

/// A Home folder and whether it holds the shared file.
type HomeFile = (PathBuf, bool);

impl Shown {
    pub fn get(&mut self, project: &Project) -> Option<HomeFile> {
        let dirs: Vec<PathBuf> = project.workspaces.iter().map(|w| w.dir.clone()).collect();
        if let Some((of, home)) = &self.0
            && *of == dirs
        {
            return home.clone();
        }
        let home = of(project).map(|home| {
            let file = home.join(shared::FILE).is_file();
            (home, file)
        });
        self.0 = Some((dirs, home.clone()));
        home
    }

    pub fn forget(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::hooks::tests::TempDir;
    use crate::projects::hooks::tests::project;

    #[test]
    fn commands_run_in_the_folder_holding_the_workspaces() {
        let tmp = TempDir::new();
        let (api, web) = (tmp.0.join("api"), tmp.0.join("web"));
        std::fs::create_dir_all(&api).unwrap();
        std::fs::create_dir_all(&web).unwrap();
        assert_eq!(dir(&project(&[&api, &web])), tmp.0);
        assert_eq!(dir(&project(&[&api])), api);
        // Nothing in common but the root: the first workspace's.
        let elsewhere = Path::new("/");
        assert_eq!(dir(&project(&[&api, elsewhere])), api);
        // A repository holding most of them wins over the folder all share.
        std::fs::create_dir_all(tmp.0.join("app/.git")).unwrap();
        let (one, two) = (tmp.0.join("app/one"), tmp.0.join("app/two"));
        let side = tmp.0.join("side");
        let all = [&side, &one, &two].map(|p| p.as_path());
        assert_eq!(dir(&project(&all)), tmp.0.join("app"));
        assert_eq!(of(&project(&[])), None);
    }

    #[test]
    fn the_home_holds_the_most_workspaces_not_the_side() {
        let dirs = [
            Path::new("/h"),
            Path::new("/h/me/gerdr"),
            Path::new("/h/w/app/api"),
            Path::new("/h/w/app/web"),
            Path::new("/h/w/app"),
        ];
        let marked = |d: &Path| {
            ["/h/me/gerdr", "/h/w/app/api", "/h/w/app/web", "/h/w/app"]
                .contains(&d.to_str().unwrap())
        };
        assert_eq!(among(&dirs, marked), Some("/h/w/app".into()));
        assert_eq!(among(&dirs, |_| false), None);
        // One repo of its own: that one.
        assert_eq!(among(&dirs[1..2], marked), Some("/h/me/gerdr".into()));
    }

    #[test]
    fn a_feature_root_under_the_home_finds_the_team_of_the_home() {
        // Workspace shop/api, a repository; team settings in shop.
        let tmp = TempDir::new();
        let (shop, api) = (tmp.0.join("shop"), tmp.0.join("shop/api"));
        std::fs::create_dir_all(api.join(".git")).unwrap();
        std::fs::create_dir_all(shop.join(".gerdr")).unwrap();
        std::fs::write(shop.join(team::FILE), "").unwrap();
        let home = of(&project(&[&api])).unwrap();
        // Project runs and the inbox ask from the Home; records and the
        // retro from the feature's root, the repository.
        assert_eq!(team_dir(&home), shop);
        assert_eq!(team_dir(&api), shop);
        let lone = tmp.0.join("lone");
        std::fs::create_dir_all(&lone).unwrap();
        assert_eq!(team_dir(&lone), lone);
    }
}
